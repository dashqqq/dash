//! Passwords that the user brings in the export file of another browser. Off at first. The
//! `vault` crate keeps them; here the user turns it on, brings them, and has them filled in.
//! `docs/VAULT.md` says what this protects from.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use engine::{Filled, ViewCommand};
use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, PathPromptOptions, Stateful, Window, div,
    prelude::*, px,
};
use tabs::TabId;
use vault::{Hello, Kind, Login};

use super::{
    BrowserEvent, BrowserWindow, LoginStep,
    popup::Anchor,
    settings::{row, section},
    sleep::site,
};
use crate::{
    controls::{main_button, quiet_button, small_button, switch, text_button},
    icons,
    popup::{Choice, Row},
    security::{self, Security},
    theme::{self, Theme},
    until_free,
};

const USE: &str = "logins";
const IN_PRIVATE: &str = "logins-in-private";
/// How many there are, because dash cannot look without the user.
const COUNT: &str = "logins-count";

/// How long the user has to choose one. Then dash forgets them.
const OPEN_FOR: Duration = Duration::from_secs(60);
/// How long a test takes to answer Windows Hello.
const PRETENDED: Duration = Duration::from_millis(500);

/// Where the logins are, and whether a test looks after them.
#[derive(Clone, Debug)]
pub struct LoginPlace {
    file: PathBuf,
    kind: Kind,
}

impl LoginPlace {
    /// A test never opens the user's own.
    pub fn new(profile: &Path, test: bool) -> Self {
        let (name, kind) = match test {
            true => ("logins-of-test", Kind::Test),
            false => ("logins", Kind::Real),
        };
        Self {
            file: profile.join(name),
            kind,
        }
    }
}

/// The logins for one page, from the answer of Windows Hello until one is filled in.
pub(super) struct Open {
    tab: TabId,
    page: String,
    logins: Vec<Login>,
    /// The one that was chosen, and the other sites that its form sends to.
    asked: Option<(String, String)>,
}

pub(super) struct Logins {
    place: LoginPlace,
    on: bool,
    in_private: bool,
    count: usize,
    open: Option<Open>,
    /// Counts the questions and locks, so that an old answer or end does nothing.
    turn: u64,
    busy: bool,
    note: Option<String>,
    /// The export file, until it is deleted or the user keeps it.
    file: Option<PathBuf>,
    help: bool,
    pretended: Hello,
}

impl Logins {
    pub fn new(place: LoginPlace, settings: &HashMap<String, String>) -> Self {
        let is_on = |name| settings.get(name).is_some_and(|it| it == "on");
        Self {
            on: is_on(USE),
            in_private: is_on(IN_PRIVATE),
            count: settings
                .get(COUNT)
                .and_then(|it| it.parse().ok())
                .unwrap_or(0),
            place,
            open: None,
            turn: 0,
            busy: false,
            note: None,
            file: None,
            help: false,
            pretended: Hello::Verified,
        }
    }
}

fn logins(count: usize) -> String {
    match count {
        1 => "1 password".into(),
        _ => format!("{count} passwords"),
    }
}

impl BrowserWindow {
    pub(super) fn login_step(
        &mut self,
        step: LoginStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Everything here is for tests.
        if self.logins.place.kind != Kind::Test {
            return;
        }
        match step {
            LoginStep::Use(on) => self.use_logins(on, window, cx),
            LoginStep::InPrivate(on) => self.use_logins_in_private(on, cx),
            LoginStep::Pretend(answer) => {
                self.logins.pretended = match answer {
                    Some(true) => Hello::Verified,
                    Some(false) => Hello::Cancelled,
                    None => Hello::Missing,
                }
            }
            LoginStep::Bring(path) => self.bring_logins(path, window, cx),
            LoginStep::DropFile => self.delete_export(window, cx),
            LoginStep::Fill(None) => self.ask_for_login(window, cx),
            LoginStep::Fill(Some(name)) => self.fill_login(&name, cx),
            LoginStep::FillAnyway => self.fill_anyway(cx),
            LoginStep::Force(site) => {
                let LoginPlace { file, kind } = &self.logins.place;
                let all = vault::load(file, *kind).unwrap_or_default();
                if let Some(login) = all.iter().find(|login| login.site == site) {
                    let login = for_engine(login, String::new());
                    self.command_active(ViewCommand::Fill(login));
                }
            }
            LoginStep::Lock => self.lock_logins(),
            LoginStep::Delete => self.delete_logins(window, cx),
        }
    }

    fn say_login(&self, what: impl Into<String>, cx: &mut Context<Self>) {
        cx.emit(BrowserEvent::Logins(what.into()));
        cx.notify();
    }

    /// Also takes back a question that Windows Hello has not answered yet.
    pub(super) fn lock_logins(&mut self) {
        self.logins.open = None;
        self.logins.turn += 1;
    }

    pub fn pc_locked(&mut self, cx: &mut Context<Self>) {
        self.lock_logins();
        if self.popup.is_at(Anchor::Key) {
            self.hide_popup(cx);
        }
    }

    pub(super) fn take_logins(&mut self) -> Option<Open> {
        self.logins.open.take()
    }

    pub(super) fn keep_logins(&mut self, open: Option<Open>) {
        self.logins.open = open;
    }

    /// Without Windows Hello, nobody could get them out again.
    fn use_logins(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.logins.note = None;
        if !on {
            self.lock_logins();
            self.logins.on = false;
            self.save_setting(USE, "off");
            self.say_login("used false", cx);
            return;
        }
        let kind = self.logins.place.kind;
        let pretended = self.logins.pretended;
        let can = cx.background_spawn(async move {
            match kind {
                Kind::Real => vault::can_ask_hello(),
                Kind::Test => pretended != Hello::Missing,
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let can = can.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                if can {
                    this.logins.on = true;
                    this.save_setting(USE, "on");
                } else {
                    this.logins.note = Some(
                        "This needs Windows Hello, which is not set up on this PC. You find it \
                         in Windows Settings, under Accounts, Sign-in options."
                            .into(),
                    );
                }
                this.say_login(format!("used {can}"), cx);
            });
        })
        .detach();
    }

    fn use_logins_in_private(&mut self, on: bool, cx: &mut Context<Self>) {
        self.logins.in_private = on;
        self.save_setting(IN_PRIVATE, if on { "on" } else { "off" });
        cx.notify();
    }

    fn note_count(&mut self, count: usize) {
        self.logins.count = count;
        self.save_setting(COUNT, count.to_string());
    }

    fn choose_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Bring".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            until_free(cx.window_handle(), cx).await;
            let _ = this.update_in(cx, |this, window, cx| this.bring_logins(path, window, cx));
        })
        .detach();
    }

    /// Asks Windows Hello, on a thread that may wait.
    fn ask_hello(&self, why: String, cx: &Context<Self>) -> gpui::Task<Hello> {
        let (kind, pretended) = (self.logins.place.kind, self.logins.pretended);
        let window = self.host.0;
        let timer = cx.background_executor().timer(PRETENDED);
        cx.background_spawn(async move {
            match kind {
                Kind::Real => vault::ask_hello(window, &why),
                Kind::Test => {
                    timer.await;
                    pretended
                }
            }
        })
    }

    fn bring_logins(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.logins.on || self.logins.busy || self.private {
            return self.say_login("refused", cx);
        }
        self.logins.busy = true;
        self.logins.note = None;
        let LoginPlace { file, kind } = self.logins.place.clone();
        let hello = self.ask_hello("Keep passwords in dash".into(), cx);
        let export = path.clone();
        let stored = cx.background_spawn(async move {
            match hello.await {
                Hello::Verified => {}
                _ => return Ok(None),
            }
            anyhow::ensure!(
                std::fs::metadata(&export)?.len() <= vault::LARGEST,
                "too large"
            );
            let mut bytes = std::fs::read(&export)?;
            let export = std::str::from_utf8(&bytes)
                .map_err(anyhow::Error::from)
                .and_then(|text| vault::read_export(text, kind));
            vault::wipe(&mut bytes);
            let export = export?;
            let mut all = match file.exists() {
                true => vault::load(&file, kind)?,
                false => Vec::new(),
            };
            let new = export.logins.len();
            vault::merge(&mut all, export.logins);
            vault::save(&file, &all, kind)?;
            anyhow::Ok(Some((new, export.skipped, all.len())))
        });
        cx.spawn_in(window, async move |this, cx| {
            let stored = stored.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                this.logins.busy = false;
                // What is open now is older.
                this.lock_logins();
                match stored {
                    Ok(Some((new, skipped, all))) => {
                        let left_out = match skipped {
                            0 => String::new(),
                            1 => " 1 line was left out: it is not for an encrypted site.".into(),
                            _ => format!(
                                " {skipped} lines were left out: they are not for encrypted sites."
                            ),
                        };
                        this.logins.note = Some(format!("{} added.{left_out}", logins(new)));
                        this.logins.file = Some(path);
                        this.note_count(all);
                        this.say_login(format!("brought {new} skipped {skipped} all {all}"), cx);
                    }
                    Ok(None) => {
                        this.logins.note = Some("Windows Hello did not confirm it.".into());
                        this.say_login("not confirmed", cx);
                    }
                    Err(error) => {
                        // The error of a reader could quote the file.
                        let kind = error.downcast_ref::<std::io::Error>().map(|it| it.kind());
                        tracing::warn!(?kind, "an export file could not be brought");
                        this.logins.note = Some(
                            "dash cannot read that file. Choose the CSV file that the other \
                             browser wrote."
                                .into(),
                        );
                        this.say_login("not readable", cx);
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn delete_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.logins.file.take() else {
            return;
        };
        let deleted = cx.background_spawn({
            let path = path.clone();
            async move { std::fs::remove_file(path).is_ok() }
        });
        cx.spawn_in(window, async move |this, cx| {
            let deleted = deleted.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                this.logins.note = Some(if deleted {
                    "The file is deleted, without the recycle bin.".into()
                } else {
                    this.logins.file = Some(path);
                    "The file could not be deleted. Close what has it open and try again.".into()
                });
                this.say_login(format!("file deleted {deleted}"), cx);
            });
        })
        .detach();
    }

    pub(super) fn delete_logins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lock_logins();
        let file = self.logins.place.file.clone();
        let deleted = cx.background_spawn(async move { std::fs::remove_file(file).is_ok() });
        cx.spawn_in(window, async move |this, cx| {
            let deleted = deleted.await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                this.logins.note = Some(if deleted {
                    "dash has deleted its file with them.".into()
                } else {
                    "They could not be deleted.".into()
                });
                if deleted {
                    this.note_count(0);
                }
                this.say_login(format!("deleted {deleted}"), cx);
            });
        })
        .detach();
    }

    /// The page on screen, if passwords may be filled in there at all.
    pub(super) fn login_page(&self) -> Option<String> {
        let on = self.logins.on && (!self.private || self.logins.in_private);
        let live = self.active_live()?;
        let url = &self.tabs.active().url;
        let kind = self.logins.place.kind;
        let safe = match security::of(url, &live.arrived, &self.warned_hosts) {
            Security::Encrypted => true,
            Security::Local => vault::HTTP_FOR_TESTS && kind == Kind::Test,
            _ => false,
        };
        let page = vault::site_of(&live.arrived, kind)?;
        (on && self.logins.count > 0 && safe && live.problem.is_none()).then_some(page)
    }

    /// Fills in a login on this page, after a click and a yes from Windows Hello, every time.
    fn ask_for_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.login_page() else {
            return self.say_login("not here", cx);
        };
        if self.logins.busy {
            return;
        }
        self.lock_logins();
        self.logins.busy = true;
        let turn = self.logins.turn;
        let tab = self.tabs.active().id;
        let LoginPlace { file, kind } = self.logins.place.clone();
        let host = page.split_once("://").map_or("", |(_, host)| host);
        let hello = self.ask_hello(format!("Fill in your password on {host}"), cx);
        let wanted = page.clone();
        let opened = cx.background_spawn(async move {
            let hello = hello.await;
            // The others are forgotten before anything else happens.
            let of_page = |mut all: Vec<Login>| {
                all.retain(|login| login.site == wanted);
                all
            };
            let all = (hello == Hello::Verified).then(|| vault::load(&file, kind).map(of_page));
            (hello, all)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (hello, all) = opened.await;
            until_free(cx.window_handle(), cx).await;
            let opened = this.update_in(cx, |this, window, cx| {
                this.logins.busy = false;
                if this.logins.turn != turn {
                    this.say_login("locked", cx);
                    return false;
                }
                let mut tell = |words: &'static str, cx: &mut Context<Self>| {
                    this.show_popup(Anchor::Key, vec![Row::Note(words.into())], None, window, cx);
                };
                let logins = match all {
                    Some(Ok(logins)) => logins,
                    Some(Err(_)) => {
                        tell("Windows could not decrypt your passwords.", cx);
                        this.say_login("not readable", cx);
                        return false;
                    }
                    None if hello == Hello::Missing => {
                        tell("Windows Hello is not set up on this PC.", cx);
                        this.say_login("hello missing", cx);
                        return false;
                    }
                    None => {
                        this.say_login("not confirmed", cx);
                        return false;
                    }
                };
                // The user said yes to this site in this tab, and to nothing else.
                if this.tabs.active().id != tab || this.login_page().as_ref() != Some(&page) {
                    this.say_login("page changed", cx);
                    return false;
                }
                this.logins.open = Some(Open {
                    tab,
                    page,
                    logins,
                    asked: None,
                });
                this.offer_logins(window, cx);
                true
            });
            if !opened.unwrap_or_default() {
                return;
            }
            cx.background_executor().timer(OPEN_FOR).await;
            until_free(cx.window_handle(), cx).await;
            let _ = this.update(cx, |this, cx| {
                if this.logins.turn == turn {
                    this.pc_locked(cx);
                }
            });
        })
        .detach();
    }

    /// One is filled in, several are shown to choose from.
    fn offer_logins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.logins.open else {
            return;
        };
        let names: Vec<_> = open.logins.iter().map(|it| it.name.clone()).collect();
        let host = site(&open.page).to_string();
        match names.as_slice() {
            [] => {
                self.lock_logins();
                let rows = vec![Row::Note(format!("No password for {host}").into())];
                self.show_popup(Anchor::Key, rows, None, window, cx);
                self.say_login("none for this site", cx);
            }
            [name] => {
                let name = name.clone();
                self.fill_login(&name, cx);
            }
            _ => {
                let mut rows = vec![Row::Title(host.into())];
                rows.extend(names.iter().map(|name| {
                    let label = match name.as_str() {
                        "" => "Without a name",
                        name => name,
                    };
                    Row::new(label.to_owned(), "", Choice::Fill(name.clone())).icon(icons::KEY)
                }));
                self.show_popup(Anchor::Key, rows, None, window, cx);
                self.say_login(format!("choose from {}", names.len()), cx);
            }
        }
    }

    pub(super) fn fill_login(&mut self, name: &str, cx: &mut Context<Self>) {
        self.fill_agreed(name, String::new(), cx);
    }

    pub(super) fn fill_anyway(&mut self, cx: &mut Context<Self>) {
        let asked = self.logins.open.as_mut().and_then(|it| it.asked.take());
        let Some((name, sites)) = asked else {
            return self.say_login("locked", cx);
        };
        self.fill_agreed(&name, sites, cx);
    }

    /// Looks again which site is there: the list may have been open for a while.
    fn fill_agreed(&mut self, name: &str, agreed: String, cx: &mut Context<Self>) {
        let Some(page) = self.login_page() else {
            return self.say_login("not here", cx);
        };
        let Some(open) = &mut self.logins.open else {
            return self.say_login("locked", cx);
        };
        if open.page != page || open.tab != self.tabs.active().id {
            self.lock_logins();
            return self.say_login("page changed", cx);
        }
        // Whatever the page answers, the others are not needed any more.
        open.logins.retain(|login| login.name == name);
        let Some(login) = open.logins.first() else {
            return self.say_login("none for this site", cx);
        };
        let login = for_engine(login, agreed);
        self.command_active(ViewCommand::Fill(login));
    }

    pub(super) fn login_filled(
        &mut self,
        tab: TabId,
        filled: Filled,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Filled::Elsewhere(sites) = filled {
            return self.ask_elsewhere(tab, sites, window, cx);
        }
        self.lock_logins();
        let (event, words) = match filled {
            Filled::Password => ("filled", None),
            Filled::Name => (
                "filled the name",
                Some("The name is there. Click the key again when it asks for the password."),
            ),
            Filled::Nothing => ("no place", Some("dash found no place for a password here.")),
            Filled::Moved => ("moved", None),
            Filled::Readable => (
                "would be readable",
                Some(
                    "This form would send your password without encryption, and others could \
                     read it on the way. dash has not filled it in.",
                ),
            ),
            Filled::Elsewhere(_) => unreachable!("handled above"),
        };
        if let Some(words) = words.filter(|_| self.tabs.active().id == tab) {
            let rows = vec![Row::Note(words.into())];
            self.show_popup(Anchor::Key, rows, None, window, cx);
        }
        self.say_login(event, cx);
    }

    /// Many sites sign people in at another address of theirs, and dash cannot know which
    /// ones belong together. The user can.
    fn ask_elsewhere(
        &mut self,
        tab: TabId,
        sites: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = self.tabs.active().id == tab;
        let open = self.logins.open.as_mut().filter(|it| here && it.tab == tab);
        let chosen = open.and_then(|open| {
            let name = open.logins.first()?.name.clone();
            open.asked = Some((name, sites.clone()));
            Some(site(&open.page).to_string())
        });
        let Some(host) = chosen else {
            self.lock_logins();
            return self.say_login("locked", cx);
        };
        let rows = vec![
            Row::Title("Send it to another site?".into()),
            Row::Note(
                format!(
                    "This page is {host}, but its form sends your password to {sites}. Fill it \
                     in only if you know that site."
                )
                .into(),
            ),
            Row::Separator,
            Row::new("Don't fill it in", "", Choice::Nothing),
            Row::new("Fill it in", "", Choice::FillAnyway).icon(icons::KEY),
        ];
        self.show_popup(Anchor::Key, rows, None, window, cx);
        self.say_login(format!("goes to {sites}"), cx);
    }

    // How it looks

    /// Only where it could do something. It does not say whether there is a password for
    /// this site, since dash does not know that before Windows Hello.
    pub(super) fn key_button(
        &self,
        theme: &'static Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.login_page()?;
        let button = small_button("key", icons::KEY, "Fill in your password", theme);
        let button = button.on_click(Self::on_click(cx, |this, window, cx| {
            if this.popup.just_closed != Some(Anchor::Key) {
                this.ask_for_login(window, cx);
            }
        }));
        Some(button.into_any_element())
    }

    /// The two ways beside each other, since neither knows of the other.
    pub(super) fn passwords_section(
        &self,
        theme: &'static Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (saves, fills) = (self.choices.passwords, self.logins.on);
        let title = section("Passwords", theme).child(
            div().pb(theme::SPACE_3).text_color(theme.muted).child(
                "The first remembers new passwords as you sign in. The second only fills in \
                 those that you bring from another browser.",
            ),
        );
        let save = switch("passwords", "Offer to save new passwords", saves, theme);
        let save = save.on_click(Self::on_click(cx, move |this, _, cx| {
            this.switch_passwords(!saves, cx);
        }));
        let save = way(
            "Save new ones",
            self.about(
                engine::Preference::Passwords,
                "Microsoft WebView2 asks after you sign in, and keeps them in dash's folder on \
                 this PC. Anyone who can use your Windows account can sign in with them. dash \
                 cannot list or export them.",
            ),
            Some(save),
            theme,
        );
        let fill = switch("logins", "Fill in passwords that I bring", fills, theme);
        let fill = fill.on_click(Self::on_click(cx, move |this, window, cx| {
            this.use_logins(!fills, window, cx);
        }));
        let fill = way(
            "Fill in those I bring",
            match self.private {
                false => {
                    "You choose the file that your other browser exports. Windows encrypts them \
                     for your account, and Windows Hello asks for you every time before dash \
                     fills one in."
                }
                true => "A private window keeps nothing. Turn this on in a normal one.",
            },
            (!self.private).then_some(fill),
            theme,
        );
        // Beside each other as long as the words have room.
        let (left, _) = self.page_origin();
        let (right, _) = self.page_margins();
        let narrow = window.viewport_size().width - left - right < px(560.);
        let ways = div()
            .flex()
            .when(narrow, |ways| ways.flex_col())
            .gap(theme::SPACE_3)
            .child(save)
            .child(fill);
        let title = title.child(ways);
        match self.private {
            true => title.into_any_element(),
            false => title.child(self.brought(theme, cx)).into_any_element(),
        }
    }

    /// What there is to do with the passwords that the user brings.
    fn brought(&self, theme: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        let state = &self.logins;
        let on = state.on;
        let title = div().flex().flex_col().pt(theme::SPACE_2);
        let note = state
            .note
            .clone()
            .map(|note| div().py(theme::SPACE_2).child(note));
        // Deleting must also work when it is off.
        let kept = (state.count > 0).then(|| {
            let count = state.count;
            row(
                format!("{} in dash", logins(count)),
                "Click the key in the address bar to fill one in",
                theme,
            )
            .child(
                text_button("logins-delete", "Delete…", theme)
                    .aria_label("Delete all passwords that dash keeps")
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        let rows = vec![
                            Row::Note(format!("Delete {} from dash?", logins(count)).into()),
                            Row::Separator,
                            Row::new("Delete", "No undo", Choice::DeleteLogins),
                            Row::new("Keep", "", Choice::Nothing),
                        ];
                        let at = Anchor::Pointer(event.position());
                        this.show_popup(at, rows, None, window, cx);
                    })),
            )
        });
        if !on {
            return title.children(note).children(kept).into_any_element();
        }
        let busy = state.busy;
        let bring = row(
            "Bring them from a file",
            "The file that your other browser writes when you export passwords",
            theme,
        )
        .child(
            text_button(
                "logins-bring",
                if busy {
                    "One moment…"
                } else {
                    "Choose the file…"
                },
                theme,
            )
            .on_click(Self::on_click(cx, move |this, window, cx| {
                if !busy {
                    this.choose_export(window, cx);
                }
            })),
        );
        let in_private = state.in_private;
        title
            .child(bring)
            .children(note)
            .children(state.file.as_ref().map(|path| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                div()
                    .py(theme::SPACE_3)
                    .flex()
                    .flex_col()
                    .gap(theme::SPACE_3)
                    .child(format!(
                        "\"{name}\" is still there, and it is plain text: whoever opens it can \
                         read every password. dash can delete the file without the recycle \
                         bin. It cannot wipe the disk: special programs may still find parts of \
                         it, and copies in backups or OneDrive stay."
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(theme::SPACE_2)
                            .child(
                                main_button("logins-drop", "Delete the file", theme).on_click(
                                    Self::on_click(cx, |this, window, cx| {
                                        this.delete_export(window, cx);
                                    }),
                                ),
                            )
                            .child(quiet_button("logins-leave", "Keep it", theme).on_click(
                                Self::on_click(cx, |this, _, cx| {
                                    this.logins.file = None;
                                    cx.notify();
                                }),
                            )),
                    )
            }))
            .child(div().ml(-theme::SPACE_3).flex().child(
                quiet_button("logins-help", "How do I get that file?", theme).on_click(
                    Self::on_click(cx, |this, _, cx| {
                        this.logins.help = !this.logins.help;
                        cx.notify();
                    }),
                ),
            ))
            .children(state.help.then(|| help(theme)))
            .children(kept)
            .child(
                row(
                    "Also in private windows",
                    "Otherwise the key is not there",
                    theme,
                )
                .child(
                    switch(
                        "logins-private",
                        "Also in private windows",
                        in_private,
                        theme,
                    )
                    .on_click(Self::on_click(cx, move |this, _, cx| {
                        this.use_logins_in_private(!in_private, cx);
                    })),
                ),
            )
            .into_any_element()
    }
}

/// One of the two ways to keep passwords.
fn way(
    name: &'static str,
    about: &'static str,
    switch: Option<Stateful<gpui::Div>>,
    theme: &'static Theme,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w_0()
        .p(theme::SPACE_4)
        .flex()
        .flex_col()
        .gap(theme::SPACE_2)
        .rounded(theme.shape.large)
        .border(theme.shape.edge)
        .border_color(theme.border)
        .bg(theme.raised)
        .child(
            div()
                .min_h(theme::CONTROL)
                .flex()
                .items_center()
                .gap(theme::SPACE_3)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name),
                )
                .children(switch),
        )
        .child(super::settings::about_line(about.into(), theme))
}

fn for_engine(login: &Login, agreed: String) -> engine::Login {
    engine::Login {
        site: login.site.clone(),
        name: login.name.clone(),
        password: login.password.show().to_owned(),
        agreed,
    }
}

fn help(theme: &'static Theme) -> impl IntoElement {
    let steps = [
        "1. In your other browser, open its list of passwords. Chrome, Brave, Opera and Vivaldi: \
         type chrome://password-manager/settings into the address bar. Edge: Settings, \
         Passwords. Firefox: the menu, Passwords.",
        "2. Choose \"Export passwords\". In Edge and Firefox it is in the menu with the three \
         dots. The browser asks who you are and saves a file.",
        "3. Come back, choose that file here, and let dash delete it afterwards.",
    ];
    div()
        .flex()
        .flex_col()
        .gap(theme::SPACE_2)
        .pb(theme::SPACE_3)
        .text_color(theme.muted)
        .children(steps)
}
