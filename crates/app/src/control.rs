//! Lets the program that started dash drive it, for tests. Only with
//! `--control`, and only over dash's own standard input.

use std::{
    io::BufRead,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use engine::{Data, Preference};
use futures::{StreamExt, channel::mpsc};
use gpui::{
    App, AppContext, AsyncApp, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, OperatingSystem, PlatformInput, ScrollDelta, ScrollEvent, Window, WindowHandle,
    point, px, size,
};
use tabs::TabId;
use ui::{
    AgentWindow, Answer, BrowserEvent, Control, DownloadControl, LoginStep, MovingStep,
    SystemColors, UpdateStep, until_free,
};

use crate::{messages, native, windows::Windows};

static LOW_MEMORY: AtomicBool = AtomicBool::new(false);
/// What a test says is in front of everything.
static GAME: Mutex<Option<String>> = Mutex::new(None);
static CONTRAST: AtomicBool = AtomicBool::new(false);
static SOLID: AtomicBool = AtomicBool::new(false);

/// As if transparency effects were turned off in Windows.
pub fn pretends_solid() -> bool {
    SOLID.load(Ordering::Relaxed)
}

/// The colors that a test wants instead of those of Windows.
pub fn pretended_colors() -> Option<SystemColors> {
    CONTRAST.load(Ordering::Relaxed).then_some(SystemColors {
        window: 0x000000,
        text: 0xffffff,
        highlight: 0x1aebff,
    })
}

pub fn pretended_game() -> Option<String> {
    GAME.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub fn pretends_low_memory() -> bool {
    LOW_MEMORY.load(Ordering::Relaxed)
}

enum Line {
    Window(Control),
    /// In dash's own interface, not in a page. Nothing else on the screen notices.
    Input(Vec<PlatformInput>),
    Keys(Vec<Keystroke>),
    /// Holds the window for this long, while Windows goes on delivering messages.
    Busy(Duration),
    LowMemory(bool),
    /// Pretends that this program has the whole screen.
    Game(Option<String>),
    /// Transparency effects are off.
    Solid(bool),
    /// Made-up high contrast colors.
    Contrast(bool),
    /// Asks dash's own window what Windows asks before it shuts down.
    SessionEnd,
    PcLocks,
    /// The screen has another scaling now, in percent.
    Scale(u16),
    /// The Alt key in a page, as dash's window notices it.
    Alt,
    Describe,
    /// What the bar above the page says.
    Notice,
    /// Paints all of the window again, for a comparison.
    Repaint,
    /// The pointer is where the test says, whatever Windows says about the real one.
    Pointer(bool),
    /// What draws the pages.
    Graphics,
    /// How it stands with new versions.
    Updates,
    /// The keys for a video.
    Steering,
    /// How the tabs are drawn.
    Tabs,
    /// The size of the window, or `None` to maximize it or put it back.
    Resize(Option<(f32, f32)>),
}

/// For example "select 3" or "never-sleep 2 on".
fn parse(line: &str) -> Option<Line> {
    // Everything after the name, for text with spaces.
    let text = line.split_once(' ').map(|(_, text)| text.to_owned());
    let mut words = line.split_whitespace();
    let name = words.next()?;
    let mut word = || words.next();
    let tab = |word: Option<&str>| Some(TabId(word?.parse().ok()?));
    let on = |word: Option<&str>| match word? {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    Some(Line::Window(match name {
        "open" => Control::Open(word()?.to_owned()),
        "go" => Control::Go(word()?.to_owned()),
        "select" => Control::Select(tab(word())?),
        "close" => Control::Close(tab(word())?),
        "sleep" => Control::SleepNow(tab(word())?),
        "sleep-anyway" => Control::SleepAnyway(tab(word())?),
        "never-sleep" => Control::NeverSleep(tab(word())?, on(word())?),
        "pin" => Control::Pin(tab(word())?, on(word())?),
        "back" => Control::Back,
        "forward" => Control::Forward,
        "layout" => Control::SwitchLayout,
        "sidebar" => Control::SwitchSidebar,
        "devices" => Control::AnswerDevices(match word()? {
            "once" => Answer::Once,
            "on" => Answer::Always,
            "off" => Answer::Block,
            "later" => Answer::Later,
            _ => return None,
        }),
        "private-window" => Control::PrivateWindow,
        "agent" => Control::Agent,
        "permissions" => Control::OpenPermissions,
        "settings" => Control::OpenSettings,
        "block" => Control::Block(on(word())?),
        "block-here" => Control::BlockHere(on(word())?),
        "blocker-file" => Control::BlockerFile(text?),
        "blocker-address" => Control::BlockerAddress(word()?.to_owned()),
        "blocker-from" => Control::BlockerFrom(word()?.to_owned()),
        "reset-permissions" => Control::ResetPermissions,
        "leave" => Control::AnswerLeave(on(word())?),
        "close-anyway" => Control::AnswerQuit(on(word())?),
        "test-still" => Control::TestStill(on(word())?),
        "fullscreen" => Control::Fullscreen,
        "memory-limit" => Control::MemoryLimit(word()?.to_owned()),
        "budget" => Control::AskBudget,
        "why" => Control::Why { ask_other: false },
        "ask-other" => Control::Why { ask_other: true },
        "save-markdown" => Control::SaveMarkdown {
            selected: false,
            path: text?,
        },
        "save-selection" => Control::SaveMarkdown {
            selected: true,
            path: text?,
        },
        "moving" => Control::Moving(match (word()?, word()) {
            ("look", _) => MovingStep::Look,
            ("read", Some(index)) => MovingStep::Read(index.parse().ok()?),
            ("bring", _) => MovingStep::Bring,
            ("undo", _) => MovingStep::Undo,
            _ => return None,
        }),
        "vault" => Control::Logins(match (word()?, word()) {
            ("use", Some(it)) => LoginStep::Use(it == "on"),
            ("private", Some(it)) => LoginStep::InPrivate(it == "on"),
            ("hello", Some("missing")) => LoginStep::Pretend(None),
            ("hello", Some(it)) => LoginStep::Pretend(Some(it == "yes")),
            ("bring", Some(path)) => LoginStep::Bring(path.into()),
            ("drop-file", _) => LoginStep::DropFile,
            ("fill", _) => LoginStep::Fill(
                text.and_then(|it| it.split_once(' ').map(|(_, name)| name.to_owned())),
            ),
            ("fill-anyway", _) => LoginStep::FillAnyway,
            ("force", Some(site)) => LoginStep::Force(site.to_owned()),
            ("lock", _) => LoginStep::Lock,
            ("delete", _) => LoginStep::Delete,
            _ => return None,
        }),
        "games" => Control::Games(on(word())?),
        "not-game" => Control::NotGame(word()?.to_owned(), on(word())?),
        "test-game" => return Some(Line::Game(text.filter(|name| name != "off"))),
        "theme" => Control::Theme(match word()? {
            "dark" => Some(true),
            "light" => Some(false),
            "system" => None,
            _ => return None,
        }),
        "watch-motion" => Control::WatchMotion(on(word())?),
        "time-key" => Control::TimeKey(text?),
        "menu" => Control::Menu,
        "tab-menu" => Control::TabMenu(TabId(word()?.parse().ok()?)),
        "focus-page" => Control::FocusPage,
        "look" => Control::Look(word()?.to_owned()),
        "accent" => Control::Accent(word()?.to_owned()),
        "section" => Control::Section(word()?.parse().ok()?),
        "tasks" => Control::OpenTasks,
        "engine" => Control::Engine(word()?.parse().ok()?),
        "graphics-card" => Control::GraphicsCard(on(word())?),
        "restart" => Control::Restart,
        "update" => Control::Update(match word()? {
            "check" => UpdateStep::Check,
            "get" => UpdateStep::Get,
            "yes" => UpdateStep::Answer(true),
            "no" => UpdateStep::Answer(false),
            "on" => UpdateStep::Look(true),
            "off" => UpdateStep::Look(false),
            days => UpdateStep::Later(days.parse().ok()?),
        }),
        "start-new-tab" => Control::StartWithNewTab(on(word())?),
        "download-folder" => Control::DownloadFolder(text?),
        "delete-data" => Control::DeleteData(match word()? {
            "sites" => Data::Sites,
            "cache" => Data::Cache,
            "forms" => Data::Forms,
            "downloads" => Data::Downloads,
            _ => return None,
        }),
        // As if the engine had said so.
        "test-refused" => Control::TestRefused(match word()? {
            "none" => Vec::new(),
            "passwords" => vec![Preference::Passwords],
            "folder" => vec![Preference::DownloadFolder],
            _ => return None,
        }),
        "test-offline" => Control::TestOffline(on(word())?),
        "certificate-warning" => Control::ShowCertificateWarning,
        "click-page" => Control::ClickAt {
            x: word()?.parse().ok()?,
            y: word()?.parse().ok()?,
            middle: word() == Some("middle"),
        },
        "test-alt" => return Some(Line::Alt),
        "describe" => return Some(Line::Describe),
        "notice" => return Some(Line::Notice),
        "tabs" => return Some(Line::Tabs),
        "graphics" => return Some(Line::Graphics),
        "updates" => return Some(Line::Updates),
        "steering" => return Some(Line::Steering),
        "test-repaint" => return Some(Line::Repaint),
        "test-pointer" => return Some(Line::Pointer(on(word())?)),
        "maximize" => return Some(Line::Resize(None)),
        "resize" => {
            let size = (word()?.parse().ok()?, word()?.parse().ok()?);
            return Some(Line::Resize(Some(size)));
        }
        // At a place, and how far.
        "wheel" => {
            let position = point(px(word()?.parse().ok()?), px(word()?.parse().ok()?));
            let event = ScrollEvent {
                position,
                delta: ScrollDelta::Pixels(point(px(0.), px(word()?.parse().ok()?))),
                ..Default::default()
            };
            let over = pointer(
                line.split_whitespace().nth(1)?,
                line.split_whitespace().nth(2)?,
            )?;
            return Some(Line::Input(vec![over, PlatformInput::Scroll(event)]));
        }
        "test-solid" => return Some(Line::Solid(on(word())?)),
        "test-contrast" => return Some(Line::Contrast(on(word())?)),
        "test-session-end" => return Some(Line::SessionEnd),
        "test-pc-locks" => return Some(Line::PcLocks),
        "test-scale" => return Some(Line::Scale(word()?.parse().ok()?)),
        // "on", "off", or the name of one.
        "companion" => match word()? {
            "on" => Control::SwitchCompanion(true),
            "off" => Control::SwitchCompanion(false),
            "quiet" => Control::QuietCompanion(true),
            "usual" => Control::QuietCompanion(false),
            "where" => Control::AskCompanion,
            name => Control::Companion(name.to_owned()),
        },
        "coat" => Control::Coat(word()?.parse().ok()?),
        "test-care" => Control::Care(word()?.parse().ok()?),
        "test-hours" => Control::Hours(word()? == "night", word()? == "away"),
        "glow" => Control::SwitchGlow(on(word())?),
        "stroll" => Control::Stroll,
        "test-fail" => Control::TestFail(word()? == "graphics"),
        "test-focus" => Control::TestFocus(on(word())?),
        "press" => Control::Press(word()?.to_owned()),
        "type" => Control::Type(word()?.to_owned()),
        "answer-notice" => Control::AnswerNotice(on(word())?),
        "quit" => Control::Quit,
        "fill-history" => Control::FillHistory(word()?.parse().ok()?),
        "address" => Control::Address(text?),
        "test-copied" => Control::Copied(text?),
        "new-tab" => Control::NewTab,
        "history" => Control::OpenHistory,
        "bookmarks" => Control::OpenBookmarks,
        "downloads" => Control::OpenDownloads,
        "bookmark" => Control::BookmarkPage,
        "import" => Control::ImportBookmarks(text?),
        "export" => Control::ExportBookmarks(text?),
        "delete-history" => Control::DeleteAllHistory,
        "choose" => Control::Choose(text?),
        "hover" => return Some(Line::Input(vec![pointer(word()?, word()?)?])),
        "lift" => return Some(Line::Input(drag(word()?, word()?, word()?, word()?)?)),
        "let-go" => {
            let up = click(word()?, word()?, MouseButton::Left)?.pop()?;
            return Some(Line::Input(vec![up]));
        }
        "click" => return Some(Line::Input(click(word()?, word()?, MouseButton::Left)?)),
        "right-click" => return Some(Line::Input(click(word()?, word()?, MouseButton::Right)?)),
        "test-busy" => {
            let time = Duration::from_millis(word()?.parse().ok()?);
            return Some(Line::Busy(time));
        }
        "keys" => {
            let keys = words
                .map(|key| Keystroke::parse_with_os(key, OperatingSystem::Windows).ok())
                .collect::<Option<_>>();
            return Some(Line::Keys(keys?));
        }
        // Never the real clipboard.
        "checksum" => Control::CheckFile(word()?.parse().ok()?, words.collect()),
        "film" => Control::ShowFilm,
        "again" => {
            use engine::AgainCommand;
            let what = match word()? {
                "arm" => Some(AgainCommand::Arm),
                "show" => Some(AgainCommand::Again),
                "toggle" => Some(AgainCommand::Toggle),
                "stop" => Some(AgainCommand::Stop),
                "state" => None,
                _ => return None,
            };
            Control::Again(tab(word())?, what)
        }
        "links" => Control::ShowLinks,
        "links-of" => Control::FilterLinks(word()?.to_owned()),
        "links-tick" => Control::TickLinks,
        "links-get" => Control::DownloadLinks,
        "sort-files" => Control::SortFiles(on(word())?),
        "download-limit" => Control::DownloadLimit,
        "download-pace" => Control::DownloadPace,
        "plain-downloads" => Control::PlainDownloads,
        "download" => {
            let what = match word()? {
                "pause" => DownloadControl::Pause,
                "resume" => DownloadControl::Resume,
                "cancel" => DownloadControl::Cancel,
                "retry" => DownloadControl::Retry,
                "open" => DownloadControl::Open,
                "open-program" => DownloadControl::OpenProgram,
                "show" => DownloadControl::ShowInFolder,
                "review" => DownloadControl::Review,
                "page" => DownloadControl::OpenPage,
                "details" => DownloadControl::Details,
                "remove" => DownloadControl::Remove,

                _ => return None,
            };
            Control::Download(what, word()?.parse().ok()?)
        }
        "low-memory" => return Some(Line::LowMemory(on(word())?)),
        _ => return None,
    }))
}

/// As with a real keyboard: buttons react when the key comes up.
fn press(key: Keystroke, window: &mut Window, cx: &mut App) {
    window.dispatch_keystroke(key.clone(), cx);
    window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke: key }), cx);
}

fn pointer(x: &str, y: &str) -> Option<PlatformInput> {
    Some(PlatformInput::MouseMove(MouseMoveEvent {
        position: point(px(x.parse().ok()?), px(y.parse().ok()?)),
        ..Default::default()
    }))
}

fn click(x: &str, y: &str, button: MouseButton) -> Option<Vec<PlatformInput>> {
    let position = point(px(x.parse().ok()?), px(y.parse().ok()?));
    let down = MouseDownEvent {
        button,
        position,
        click_count: 1,
        ..Default::default()
    };
    let up = MouseUpEvent {
        button,
        position,
        click_count: 1,
        ..Default::default()
    };
    let events = [PlatformInput::MouseDown(down), PlatformInput::MouseUp(up)];
    Some(std::iter::once(pointer(x, y)?).chain(events).collect())
}

/// Presses the button and moves on, but does not let go.
fn drag(x: &str, y: &str, to_x: &str, to_y: &str) -> Option<Vec<PlatformInput>> {
    let mut events = click(x, y, MouseButton::Left)?;
    events.pop();
    let mut to = pointer(to_x, to_y)?;
    if let PlatformInput::MouseMove(to) = &mut to {
        to.pressed_button = Some(MouseButton::Left);
    }
    events.push(to);
    Some(events)
}

/// Reads lines on a thread of their own, which ends with dash.
fn read_lines() -> Option<mpsc::UnboundedReceiver<String>> {
    let (sender, lines) = mpsc::unbounded();
    let started = std::thread::Builder::new()
        .name("control".into())
        .spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                // .NET puts this mark before the first word on a console with UTF-8.
                let line = line.trim_start_matches('\u{feff}').to_owned();
                if sender.unbounded_send(line).is_err() {
                    break;
                }
            }
        });
    if let Err(error) = started {
        tracing::error!(%error, "test commands are not available");
        return None;
    }
    Some(lines)
}

/// Runs test commands.
/// A line that starts with "private" goes to the private window opened last.
pub fn listen(windows: Windows, cx: &AsyncApp) {
    let Some(mut lines) = read_lines() else {
        return;
    };
    cx.spawn(async move |cx| {
        while let Some(line) = lines.next().await {
            let (window, line) = match line.strip_prefix("private ") {
                Some(line) => (windows.last_private(), line),
                None => (windows.first(), line.as_str()),
            };
            let Some(window) = window else {
                tracing::warn!("no window for a test command");
                continue;
            };
            until_free(window.into(), cx).await;
            match parse(line) {
                Some(Line::Window(command)) => {
                    let _ = window.update(cx, |view, window, cx| view.control(command, window, cx));
                }
                // Not through the view: it must be free when the event reaches it.
                Some(Line::Input(events)) => {
                    let _ = cx.update_window(window.into(), |_, window, cx| {
                        for event in events {
                            window.dispatch_event(event, cx);
                        }
                    });
                }
                Some(Line::Busy(time)) => {
                    let _ = cx.update_window(window.into(), |_, window, _| {
                        // While drawing: GPUI starts no task inside another one.
                        window.on_next_frame(move |_, _| native::pump(time));
                        window.refresh();
                    });
                }
                Some(Line::Keys(keys)) => {
                    let _ = cx.update_window(window.into(), |_, window, cx| {
                        for key in keys {
                            press(key, window, cx);
                        }
                    });
                }
                Some(Line::Alt) => {
                    if let Ok(host) = window.update(cx, |view, _, _| view.host()) {
                        std::thread::spawn(move || {
                            say(&format!("alt over {}", messages::tap_alt(host)));
                        });
                    }
                }
                Some(Line::Describe) => {
                    if let Ok(text) =
                        window.update(cx, |view, window, cx| view.describe(window, cx))
                    {
                        say(&format!("is {text}"));
                    }
                }
                Some(Line::Pointer(on)) => gpui_platform_windows::pretend_pointer(on),
                Some(Line::Repaint) => {
                    gpui_platform_windows::paint_everything();
                    let _ = window.update(cx, |_, window, _| window.refresh());
                }
                Some(Line::Graphics) => {
                    if let Ok(text) = window.update(cx, |view, _, _| view.describe_graphics()) {
                        say(&text);
                    }
                }
                Some(Line::Steering) => {
                    if let Ok(text) = window.update(cx, |view, _, _| view.describe_steering()) {
                        say(&format!("steering {text}"));
                    }
                }
                Some(Line::Updates) => {
                    if let Ok(text) = window.update(cx, |view, _, _| view.describe_updates()) {
                        say(&format!("updates {text}"));
                    }
                }
                Some(Line::Notice) => {
                    if let Ok(text) = window.update(cx, |view, _, _| view.notice_text()) {
                        say(&format!("notice {}", text.unwrap_or_default()));
                    }
                }
                Some(Line::Tabs) => {
                    if let Ok(text) =
                        window.update(cx, |view, window, _| view.describe_tabs(window))
                    {
                        say(&format!("tabs {text}"));
                    }
                }
                Some(Line::Resize(to)) => {
                    let _ = cx.update_window(window.into(), |_, window, _| match to {
                        Some((width, height)) => window.resize(size(px(width), px(height))),
                        None => window.zoom_window(),
                    });
                }
                Some(Line::Solid(on)) => {
                    SOLID.store(on, Ordering::Relaxed);
                }
                Some(Line::Contrast(on)) => {
                    CONTRAST.store(on, Ordering::Relaxed);
                }
                Some(Line::SessionEnd) => {
                    let host = window.update(cx, |view, _, _| view.host());
                    if let Ok(host) = host {
                        let may_end = messages::ask(host);
                        say(&format!("session may end {may_end}"));
                    }
                }
                Some(Line::Scale(percent)) => {
                    if let Ok(host) = window.update(cx, |view, _, _| view.host()) {
                        messages::pretend_scale(host, percent);
                    }
                }
                Some(Line::PcLocks) => {
                    if let Ok(host) = window.update(cx, |view, _, _| view.host()) {
                        messages::pc_locks(host);
                    }
                }
                Some(Line::Game(name)) => {
                    *GAME.lock().unwrap_or_else(PoisonError::into_inner) = name;
                }
                Some(Line::LowMemory(low)) => LOW_MEMORY.store(low, Ordering::Relaxed),
                None => tracing::warn!("unreadable test command"),
            }
        }
    })
    .detach();
}

/// The same for the window of an agent. It has only presses, keys and a description.
pub fn listen_agent(window: WindowHandle<AgentWindow>, cx: &AsyncApp) {
    let Some(mut lines) = read_lines() else {
        return;
    };
    cx.spawn(async move |cx| {
        while let Some(line) = lines.next().await {
            until_free(window.into(), cx).await;
            if line == "quit" {
                let _ = window.update(cx, |_, window, _| window.remove_window());
                continue;
            }
            match parse(&line) {
                Some(Line::Input(events)) => {
                    let _ = cx.update_window(window.into(), |_, window, cx| {
                        for event in events {
                            window.dispatch_event(event, cx);
                        }
                    });
                }
                Some(Line::Keys(keys)) => {
                    let _ = cx.update_window(window.into(), |_, window, cx| {
                        for key in keys {
                            press(key, window, cx);
                        }
                    });
                }
                Some(Line::Describe) => {
                    let text = window.update(cx, |view, window, _| view.describe(window));
                    if let Ok(text) = text {
                        say(&format!("is {text}"));
                    }
                }
                _ => tracing::warn!("unreadable test command"),
            }
        }
    })
    .detach();
}

/// Prints dash's own events for the program that started it.
pub fn report(event: &BrowserEvent) {
    let text = match event {
        BrowserEvent::TabSlept { tab, unloaded } => {
            let depth = if *unloaded { "unloaded" } else { "suspended" };
            format!("slept {} {depth}", tab.0)
        }
        BrowserEvent::VideoRead { tab, colors } => format!("video {} {colors:?}", tab.0),
        BrowserEvent::CloseQuestion { tabs } => format!("window asks for {tabs}"),
        BrowserEvent::Refused(what) => format!("refused {what:?}"),
        BrowserEvent::DataDeleted(data, ok) => format!("deleted {data:?} {ok}"),
        BrowserEvent::TabWoke(tab) => format!("woke {}", tab.0),
        BrowserEvent::Blocking(state) => format!("blocking {state:?}"),
        BrowserEvent::SiteAsks(tab) => format!("asks {}", tab.0),
        BrowserEvent::AudioStarted(tab) => format!("audio {} started", tab.0),
        BrowserEvent::AudioStopped(tab) => format!("audio {} stopped", tab.0),
        BrowserEvent::DownloadStarted(tab) => format!("download {} started", tab.0),
        BrowserEvent::DownloadFinished { tab, ok } => format!("download {} finished {ok}", tab.0),
        BrowserEvent::DownloadChanged {
            id,
            phase,
            received,
        } => format!("file {id} {phase} {received}"),
        BrowserEvent::KeyShown(time) => format!("key {:.2}", time.as_secs_f64() * 1000.),
        // Said with the numbers, by `watched`.
        BrowserEvent::Companion(None) => "companion nowhere".into(),
        BrowserEvent::Companion(Some((x, y, doing))) => {
            format!("companion at {x} {y} {doing}")
        }
        BrowserEvent::Captures(tab, uses) => {
            let parts = [
                (uses.camera, "camera"),
                (uses.microphone, "microphone"),
                (uses.screen, "screen"),
            ];
            let parts = parts.iter().filter(|(on, _)| *on).map(|(_, name)| *name);
            let parts = parts.collect::<Vec<_>>().join(" ");
            format!("uses {} {parts}", tab.0)
        }
        BrowserEvent::Moved | BrowserEvent::Budget => return,
        BrowserEvent::PathKnown(summary) => format!("path {summary}"),
        BrowserEvent::BroughtOver(what) => format!("moving {what}"),
        BrowserEvent::HasAlready(id) => format!("file {id} is there already"),
        BrowserEvent::Checked(id, what) => format!("checksum {id} {what}"),
        BrowserEvent::Film(what) => format!("film {what}"),
        BrowserEvent::Again(what) => format!("again {what}"),
        BrowserEvent::Links(what) => format!("links {what}"),
        BrowserEvent::Logins(what) => format!("vault {what}"),
        BrowserEvent::Markdown(None) => "markdown none".into(),
        BrowserEvent::Markdown(Some(letters)) => format!("markdown {letters}"),
        BrowserEvent::Game(on) => format!("game {}", if *on { "on" } else { "off" }),
        BrowserEvent::Suggested { found, shown } => {
            let ms = |time: &std::time::Duration| time.as_secs_f64() * 1000.;
            format!("suggested {:.2} {:.2}", ms(shown), ms(found))
        }
    };
    say(&text);
}

/// Every time from one frame to the next, in milliseconds.
pub fn watched(times: &[std::time::Duration]) {
    let times = times
        .iter()
        .map(|time| format!("{:.2}", time.as_secs_f64() * 1000.));
    say(&format!("frames {}", times.collect::<Vec<_>>().join(" ")));
}

pub fn say(text: &str) {
    println!(
        "dash {} {text}",
        native::process_age_ms().unwrap_or_default()
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_read_and_nonsense_is_not() {
        let command = |line| match parse(line) {
            Some(Line::Window(command)) => Some(command),
            _ => None,
        };
        assert_eq!(command("select 3"), Some(Control::Select(TabId(3))));
        let never = Control::NeverSleep(TabId(2), true);
        assert_eq!(command("never-sleep 2 on"), Some(never));
        let retry = Control::Download(DownloadControl::Retry, 4);
        assert_eq!(command("download retry 4"), Some(retry));
        assert_eq!(command("address a b"), Some(Control::Address("a b".into())));
        for line in [
            "",
            "address",
            "download start 1",
            "select",
            "select x",
            "pin 2",
            "what 3",
        ] {
            assert!(parse(line).is_none(), "{line}");
        }
        assert!(matches!(
            parse("low-memory on"),
            Some(Line::LowMemory(true))
        ));
    }
}
