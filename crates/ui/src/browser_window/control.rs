//! What tests can do from outside, through the same code as a click.

use engine::ViewCommand;
use gpui::{Context, Window};
use tabs::TabId;

use super::{Answer, BrowserWindow, DownloadAction, Setting, links::Shown, markdown::Wanted};
use crate::{commands::Command, popup::TabAction};

/// Of moving in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MovingStep {
    Look,
    /// The place of a browser in the list.
    Read(usize),
    Bring,
    Undo,
}

/// Of passwords from another browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginStep {
    Use(bool),
    InPrivate(bool),
    /// What Windows Hello answers. `None` is that it is not set up.
    Pretend(Option<bool>),
    Bring(std::path::PathBuf),
    /// Delete the export file.
    DropFile,
    /// Like the key in the address bar, and then this name if there are several.
    Fill(Option<String>),
    /// Also if the form sends it to another site.
    FillAnyway,
    /// Skips what dash checks, to see whether the engine checks too.
    Force(String),
    Lock,
    Delete,
}

/// What a test does with updates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStep {
    /// "Check now" in the settings, and the switch there.
    Check,
    Look(bool),
    /// The first or the second button of the bar.
    Answer(bool),
    /// "Update now" in the settings.
    Get,
    /// So many days pass.
    Later(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    Logins(LoginStep),
    Moving(MovingStep),
    Open(String),
    TabMenu(TabId),
    /// Like a click in the page.
    FocusPage,
    /// In the selected tab.
    Go(String),
    Select(TabId),
    Close(TabId),
    SleepNow(TabId),
    /// And the answer to what dash may ask then: "Put to sleep".
    SleepAnyway(TabId),
    NeverSleep(TabId, bool),
    Pin(TabId, bool),
    Back,
    Forward,
    SwitchLayout,
    /// Names or icons only.
    SwitchSidebar,
    /// Answer the question about the camera, for example, of the selected tab.
    AnswerDevices(Answer),
    PrivateWindow,
    Agent,
    OpenPermissions,
    ResetPermissions,
    OpenSettings,
    Block(bool),
    /// On the site of the selected tab.
    BlockHere(bool),
    /// Installs the ad blocker from this file.
    BlockerFile(String),
    /// Like "Turn on", from another place.
    BlockerFrom(String),
    /// Where the button for ad blocking gets its file.
    BlockerAddress(String),
    /// Answer "Leave this page?" of the selected tab.
    AnswerLeave(bool),
    /// Answer dash's own question before the window closes.
    AnswerQuit(bool),
    /// Presses a key in the selected page.
    Press(String),
    /// Types into the selected page.
    Type(String),
    ClickAt {
        x: i32,
        y: i32,
        middle: bool,
    },
    /// Behave as if Windows animations were off.
    TestStill(bool),
    Fullscreen,
    /// Reports how even the frames were since it was turned on.
    WatchMotion(bool),
    /// Types this and reports when it is on the screen.
    TimeKey(String),
    /// The main menu.
    Menu,
    /// Look dark or light, or as Windows says.
    Theme(Option<bool>),
    MemoryLimit(String),
    /// Reports what dash uses and which tabs keep it from using less.
    AskBudget,
    Games(bool),
    /// This program is no game, or is one again.
    NotGame(String, bool),
    Look(String),
    /// As it is saved: "theme", "windows" or six digits.
    Accent(String),
    /// A part of the settings, by its number.
    Section(usize),
    OpenTasks,
    /// Checks the way to the site of the selected tab, or asks the other name service.
    Why {
        ask_other: bool,
    },
    /// Into this file: the page, or what is selected in it.
    SaveMarkdown {
        selected: bool,
        path: String,
    },
    /// Picks a search engine by its place, or "new-tab" or "tabs" for the start.
    Engine(usize),
    StartWithNewTab(bool),
    GraphicsCard(bool),
    /// As the button in the settings does.
    Restart,
    Update(UpdateStep),
    DownloadFolder(String),
    DeleteData(engine::Data),
    /// Whether every request fails as without a network.
    /// As if the engine had not taken these settings.
    TestRefused(Vec<engine::Preference>),
    TestOffline(bool),
    ShowCertificateWarning,
    SwitchCompanion(bool),
    QuietCompanion(bool),
    Companion(String),
    Coat(usize),
    /// Any tab above this many MB is heavy, and the companion looks for one now.
    Care(u32),
    /// Tells the companion that it is night, and that nobody is there.
    Hours(bool, bool),
    /// Says what the companion is up to.
    AskCompanion,
    SwitchGlow(bool),
    Stroll,
    /// Makes up a history of this many pages.
    FillHistory(u32),
    /// Types into the address bar.
    Address(String),
    /// As if this text had been copied. The real clipboard belongs to the whole PC.
    Copied(String),
    NewTab,
    OpenHistory,
    OpenBookmarks,
    OpenDownloads,
    BookmarkPage,
    ImportBookmarks(String),
    ExportBookmarks(String),
    DeleteAllHistory,
    Download(DownloadControl, i64),
    DownloadLimit,
    /// The next speed for the day.
    DownloadPace,
    /// WebView2 fetches everything, to compare with it.
    PlainDownloads,
    /// As if this text had been copied.
    CheckFile(i64, String),
    /// Lists what the page links to, then as in that list.
    ShowFilm,
    /// Nothing asks how the video stands.
    Again(TabId, Option<engine::AgainCommand>),
    ShowLinks,
    /// "files", "others" or the name of a kind.
    FilterLinks(String),
    TickLinks,
    DownloadLinks,
    SortFiles(bool),
    /// Picks the row of the open menu that starts with this text.
    Choose(String),
    /// Behave as if dash had the focus, or did not.
    TestFocus(bool),
    /// What draws the pages fails, or only the page.
    TestFail(bool),
    /// As with the window's close button.
    AnswerNotice(bool),
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadControl {
    Pause,
    Resume,
    Cancel,
    Retry,
    Open,
    /// Answers "Open it?" with yes.
    OpenProgram,
    ShowInFolder,
    Review,
    OpenPage,
    Details,
    Remove,
}

impl BrowserWindow {
    /// What a test cannot see from outside, in one line.
    pub fn describe_budget(&self) -> String {
        let (used, limit, held) = self.budget();
        let held = held.iter().map(|(id, held)| format!(" {}:{held:?}", id.0));
        let mb = |mb: Option<u32>| mb.map_or("-".into(), |mb| mb.to_string());
        format!("{} {}{}", mb(used), mb(limit), held.collect::<String>())
    }

    pub fn describe(&self, window: &Window, cx: &Context<Self>) -> String {
        let tab = self.tabs.active();
        let tile = self.tile_with_keyboard(window, cx);
        let focus = if self.page_has_focus {
            "page"
        } else if self.address_focused(window, cx) {
            "address"
        } else if self.search_focused(window, cx) {
            "search"
        } else if self.tab_search_focused(window, cx) {
            "tab search"
        } else if self.find_focused(window, cx) {
            "find"
        } else if self.tab_list.is_focused(window) {
            "tabs"
        } else if self.library.list.is_focused(window) {
            "list"
        } else if let Some(look) = tile {
            look.name()
        } else if self.control_focused(window, cx) {
            "control"
        } else {
            "none"
        };
        let found = self
            .find
            .as_ref()
            .map(|it| format!("{} of {}", it.active, it.count));
        let found = found.unwrap_or("nothing".into());
        let problem = self.problem().map(|problem| format!("{problem:?}"));
        let screen = self.screen().map(|screen| screen.title());
        let theme = crate::theme::Theme::of(window);
        let look = if theme.is_high_contrast() {
            "contrast"
        } else if theme.is_dark() {
            "dark"
        } else {
            "light"
        };
        format!(
            "tab {} of {}, focus {focus}, problem {}, screen {}, menu {}, look {look}, search {}, \
             notice {}, key {}, welcome {}, zoom {:.0}, found {found}, {}, at {}, words {}, copied {}, looks for {}, guide {}, theme {}, named {}, bar {:?}, shown {}",
            tab.id.0,
            self.tabs.list().len(),
            problem.as_deref().unwrap_or("none"),
            screen.unwrap_or("none"),
            self.popup.is_shown(),
            self.choices.engine.name(),
            self.notice.is_some(),
            self.login_page().is_some(),
            self.shows_welcome(),
            self.zoom_now(),
            self.describe_side(),
            tab.url,
            self.search.read(cx).text(),
            crate::text_input::pretended_clipboard().unwrap_or_default(),
            self.find_input.read(cx).text(),
            self.describe_guide(),
            self.describe_theme(),
            self.company.name.read(cx).text(),
            self.address_mark(cx),
            self.address.read(cx).text(),
        )
    }

    /// How long each frame took to follow the one before it.
    pub fn motion_seen(&self) -> &[std::time::Duration] {
        &self.motion_seen
    }

    fn time_key(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let typed = std::time::Instant::now();
        self.focus_address(window, cx);
        self.address
            .update(cx, |input, cx| input.set_text(text, window, cx));
        self.address_edited(window, cx);
        cx.notify();
        // The first frame draws it. When the next begins, that one was shown.
        let this = cx.weak_entity();
        window.on_next_frame(move |window, _| {
            window.refresh();
            window.on_next_frame(move |_, cx| {
                let _ = this.update(cx, |_, cx| {
                    cx.emit(super::BrowserEvent::KeyShown(typed.elapsed()));
                });
            });
        });
    }

    pub fn control(&mut self, command: Control, window: &mut Window, cx: &mut Context<Self>) {
        match command {
            Control::Open(url) => self.open_tab(url, false, window, cx),
            Control::Select(id) => self.select_tab(id, window, cx),
            Control::Close(id) => self.close_tab(id, window, cx),
            Control::SleepNow(id) => self.change_tab(id, TabAction::SleepNow, window, cx),
            Control::SleepAnyway(id) => {
                self.put_to_sleep(id, true, window, cx);
            }
            Control::NeverSleep(id, never) => {
                self.change_tab(id, TabAction::NeverSleep(never), window, cx);
            }
            Control::Pin(id, pin) => self.change_tab(id, TabAction::Pin(pin), window, cx),
            Control::TabMenu(id) => {
                let at = gpui::point(gpui::px(60.), gpui::px(60.));
                self.show_tab_menu(id, at, window, cx);
            }
            Control::FocusPage => self.focus_page(window, cx),
            Control::Go(url) => {
                let effects = self.tabs.navigate(url);
                self.apply(effects, window, cx);
            }
            Control::Back => self.run(Command::Back, window, cx),
            Control::Forward => self.run(Command::Forward, window, cx),
            Control::SwitchLayout => self.run(Command::SwitchLayout, window, cx),
            Control::SwitchSidebar => self.run(Command::SwitchSidebar, window, cx),
            Control::AnswerDevices(answer) => self.answer_devices(answer, window, cx),
            Control::Agent => self.run(Command::Agent, window, cx),
            Control::PrivateWindow => self.run(Command::PrivateWindow, window, cx),
            Control::OpenSettings => self.run(Command::Settings, window, cx),
            Control::Block(on) => self.switch_blocking(on, cx),
            Control::BlockHere(on) => self.switch_blocking_here(on, cx),
            Control::BlockerFrom(url) => self.fetch_blocker(url, cx),
            Control::BlockerAddress(url) => self.set_blocker_address(url),
            Control::BlockerFile(path) => self.install_blocker(path.into(), cx),
            Control::ResetPermissions => self.reset_permissions(window, cx),
            Control::OpenPermissions => self.run(Command::Permissions, window, cx),
            Control::AnswerLeave(leave) => self.command_active(ViewCommand::AnswerLeave(leave)),
            Control::AnswerQuit(leave) => self.answer_leaving(leave, window, cx),
            Control::TestRefused(what) => self.preferences_refused(what, cx),
            Control::Press(key) => self.command_active(ViewCommand::PressKey(key)),
            Control::Type(text) => self.command_active(ViewCommand::InsertText(text)),
            Control::ClickAt { x, y, middle } => {
                self.command_active(ViewCommand::ClickAt { x, y, middle });
            }
            Control::TestStill(on) => {
                self.reduced_motion = on;
                self.update_companion(window, cx);
                self.update_glow(window, cx);
            }
            Control::Fullscreen => self.run(Command::Fullscreen, window, cx),
            Control::Look(name) => {
                if let Some(look) = crate::theme::Look::from_setting(&name) {
                    self.set_choice(Setting::Look(look), window, cx);
                }
            }
            Control::Accent(name) => {
                if let Some(accent) = crate::theme::Accent::from_setting(&name) {
                    self.set_choice(Setting::Accent(accent), window, cx);
                }
            }
            Control::Section(number) => {
                if let Some(&section) = super::settings::Section::ALL.get(number) {
                    self.show_section(section, window, cx);
                }
            }
            Control::WatchMotion(on) => {
                let times = crate::motion::watch(on);
                if !on {
                    cx.emit(super::BrowserEvent::Moved);
                    self.motion_seen = times;
                }
            }
            Control::TimeKey(text) => self.time_key(&text, window, cx),
            Control::Menu => {
                self.show_main_menu(window, cx);
                // As a click does. The keyboard has "keys alt-f".
                self.popup_list.update(cx, |list, cx| list.select_none(cx));
            }
            Control::MemoryLimit(limit) => {
                self.set_memory_limit(super::Limit::from_setting(Some(&limit)), cx);
            }
            Control::AskBudget => cx.emit(super::BrowserEvent::Budget),
            Control::Games(on) => self.switch_games(on, cx),
            Control::NotGame(name, except) => self.except_game(name, except, cx),
            Control::Theme(dark) => self.set_choice(Setting::Dark(dark), window, cx),
            Control::OpenTasks => self.run(Command::Tasks, window, cx),
            Control::Why { ask_other: true } => self.ask_other_service(window, cx),
            Control::Why { .. } => self.run(Command::WhyNot, window, cx),
            Control::SaveMarkdown { selected, path } => {
                self.read_page(selected, Wanted::Save(Some(path.into())), cx);
            }
            Control::Engine(index) => self.set_choice(Setting::Engine(index), window, cx),
            Control::GraphicsCard(on) => self.use_graphics_card(on, cx),
            Control::Restart => self.send(crate::Action::AskRestart(self.host)),
            Control::Update(step) => match step {
                UpdateStep::Check => self.check_now(cx),
                UpdateStep::Look(on) => self.look_by_itself(on, cx),
                UpdateStep::Answer(yes) => {
                    if matches!(self.notice, Some(super::Notice::Update(_))) {
                        self.answer_notice(yes, window, cx);
                    }
                }
                UpdateStep::Get => self.get_update(window, cx),
                UpdateStep::Later(days) => self.updates.ahead += days * 24 * 60 * 60,
            },
            Control::StartWithNewTab(on) => self.set_choice(Setting::NewTab(on), window, cx),
            Control::DownloadFolder(path) => {
                self.use_download_folder(Some(path.into()), window, cx)
            }
            Control::DeleteData(data) => self.set_choice(Setting::Delete(data), window, cx),
            Control::TestOffline(on) => self.command_active(ViewCommand::PretendOffline(on)),
            Control::ShowCertificateWarning => self.show_certificate_warning(window, cx),
            Control::SwitchCompanion(on) => self.switch_companion(on, window, cx),
            Control::QuietCompanion(quiet) => self.make_quiet(quiet, window, cx),
            Control::Companion(name) => {
                if let Some(kind) = crate::companion::Kind::from_setting(&name) {
                    self.choose_companion(kind, window, cx);
                }
            }
            Control::Coat(coat) => self.choose_coat(coat, cx),
            Control::Care(mb) => self.care_now(mb),
            Control::Hours(night, away) => self.pretend_hours(night, away, window, cx),
            Control::AskCompanion => {
                cx.emit(super::BrowserEvent::Companion(self.companion_place(window)))
            }
            Control::SwitchGlow(on) => self.switch_glow(on, window, cx),
            Control::Stroll => {
                if let Some(it) = &mut self.company.it {
                    it.stroll_soon();
                }
                self.company.rest();
                self.update_companion(window, cx);
            }
            Control::FillHistory(pages) => self.store.fill_for_test(pages),
            Control::Address(text) => {
                self.focus_address(window, cx);
                self.address
                    .update(cx, |input, cx| input.set_text(&text, window, cx));
                self.address_edited(window, cx);
            }
            Control::Copied(text) => crate::text_input::pretend_clipboard(text),
            Control::NewTab => self.run(Command::NewTab, window, cx),
            Control::OpenHistory => self.run(Command::History, window, cx),
            Control::OpenBookmarks => self.run(Command::Bookmarks, window, cx),
            Control::OpenDownloads => self.run(Command::Downloads, window, cx),
            Control::BookmarkPage => self.run(Command::BookmarkPage, window, cx),
            Control::ImportBookmarks(path) => self.import_from(path.into(), window, cx),
            Control::ExportBookmarks(path) => self.export_to(path.into(), cx),
            Control::DeleteAllHistory => {
                self.delete_history(storage::Span::Everything, None, window, cx);
            }
            Control::Choose(label) => {
                if let Some(choice) = self.popup_list.read(cx).find(&label) {
                    self.choose(choice, window, cx);
                }
            }
            Control::DownloadLimit => self.change_download_limit(window, cx),
            Control::CheckFile(id, copied) => self.check_file(id, Some(copied), window, cx),
            Control::ShowFilm => self.show_film(window, cx),
            Control::Again(tab, what) => {
                self.command_page(tab, what.map_or(ViewCommand::AskAgain, ViewCommand::Again));
            }
            Control::ShowLinks => self.show_links(window, cx),
            Control::FilterLinks(name) => {
                let kind = engine::FileKind::ALL
                    .iter()
                    .find(|kind| kind.name() == name);
                let shown = match (kind, name.as_str()) {
                    (Some(&kind), _) => Shown::Kind(kind),
                    (None, "others") => Shown::Others,
                    _ => Shown::Files,
                };
                self.filter_links(shown, cx);
            }
            Control::TickLinks => self.tick_links(cx),
            Control::DownloadLinks => self.download_links(window, cx),
            Control::SortFiles(on) => self.sort_files(on, cx),
            Control::DownloadPace => self.change_pace(false, window, cx),
            Control::PlainDownloads => self.speeds.is_off = true,
            Control::Download(what, id) => {
                let action = match what {
                    DownloadControl::Pause => DownloadAction::Pause,
                    DownloadControl::Resume => DownloadAction::Resume,
                    DownloadControl::Cancel => DownloadAction::Cancel,
                    DownloadControl::Retry => DownloadAction::Retry,
                    DownloadControl::Open => DownloadAction::Open,
                    DownloadControl::OpenProgram => DownloadAction::OpenProgram(true),
                    DownloadControl::ShowInFolder => DownloadAction::ShowInFolder,
                    DownloadControl::Review => DownloadAction::Review,
                    DownloadControl::OpenPage => DownloadAction::OpenPage,
                    DownloadControl::Details => DownloadAction::Details,
                    DownloadControl::Remove => DownloadAction::Remove,
                };
                self.change_download(id, action, window, cx);
            }
            Control::TestFail(graphics) => {
                self.command_page(self.tabs.active().id, engine::ViewCommand::Fail(graphics));
            }
            Control::TestFocus(on) => {
                self.test_focus = Some(on);
                self.update_companion(window, cx);
                self.update_glow(window, cx);
            }
            Control::AnswerNotice(accept) => self.answer_notice(accept, window, cx),
            Control::Logins(step) => self.login_step(step, window, cx),
            Control::Moving(MovingStep::Look) => self.choose_browser_again(window, cx),
            Control::Moving(MovingStep::Read(index)) => self.read_browser(index, window, cx),
            Control::Moving(MovingStep::Bring) => self.bring_over(window, cx),
            Control::Moving(MovingStep::Undo) => self.undo_moving(window, cx),
            Control::Quit => self.quit(window, cx),
        }
        cx.notify();
    }
}
