//! dash's windows: the normal one, and any number of private ones. Each event goes to
//! the window whose page it is about.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use engine::{EngineCommand, EngineEvent, HostWindow};
use futures::{StreamExt, channel::mpsc::UnboundedSender};
use gpui::{
    App, AppContext, AsyncApp, Bounds, DisplayId, TitlebarOptions, WindowBounds, WindowHandle,
    WindowId, WindowOptions, point, px, size,
};
use storage::{Saved, Store};
use ui::{Action, BrowserWindow, HELPERS, LoginPlace, Pulse, Startup, TestTimes, until_free};

use crate::{
    control,
    games::Watch,
    messages, native,
    options::{Place, is_web_address},
    place::{Screen, Spot, open_at},
};

/// How often background tabs are looked at.
pub const TICK: Duration = Duration::from_secs(2);
/// A window that was not moved for so long stays there.
const SETTLED: Duration = Duration::from_millis(250);

/// Each window numbers its tabs from a multiple of this.
const NUMBERS: u64 = 1 << 40;

pub type Handle = WindowHandle<BrowserWindow>;

/// How a new window looks.
pub fn look(cx: &App, place: Place, last: Option<Spot>) -> WindowOptions {
    if place.is_quiet() {
        native::stay_quiet();
    }
    let mut least = [500., 360.];
    let mut maximized = false;
    let (bounds, display) = if let Place::Fixed([left, top, width, height]) = place {
        let bounds = Bounds::new(
            point(px(left as f32), px(top as f32)),
            size(px(width as f32), px(height as f32)),
        );
        // Without its screen, GPUI would open it in the middle of the main one.
        let mut all = cx.displays().into_iter();
        let display = all.find(|it| it.bounds().contains(&bounds.center()));
        let display = display.expect("no screen has the place for test windows");
        (bounds, Some(display.id()))
    } else if let Some(opening) = open_at(last.as_ref(), &screens(place)) {
        (least, maximized) = (opening.least, opening.maximized);
        let [left, top, right, bottom] = opening.edges;
        let scale = opening.screen.scale;
        // GPUI counts half of the invisible border above the window, where there is none.
        let top = top + native::border_above(scale);
        let bounds = Bounds::new(
            point(px(left as f32 / scale), px(top as f32 / scale)),
            size(
                px((right - left) as f32 / scale),
                px((bottom - opening.edges[1]) as f32 / scale),
            ),
        );
        (bounds, Some(DisplayId::new(opening.screen.id)))
    } else {
        (Bounds::centered(None, size(px(1200.), px(800.)), cx), None)
    };
    WindowOptions {
        display_id: display,
        // A test window beside someone's work must not take the keyboard.
        focus: !place.is_quiet(),
        window_bounds: Some(match maximized {
            true => WindowBounds::Maximized(bounds),
            false => WindowBounds::Windowed(bounds),
        }),
        window_min_size: Some(size(px(least[0]), px(least[1]))),
        titlebar: Some(TitlebarOptions {
            title: Some("dash".into()),
            // dash draws its own, with the buttons of the window in it.
            appears_transparent: true,
            ..Default::default()
        }),
        // The limit for windows that nobody uses is in `frame_demand.rs`: this one would also
        // hold while the pointer is over dash.
        inactive_frame_interval: None,
        ..Default::default()
    }
}

fn screens(place: Place) -> Vec<Screen> {
    let mut screens = native::screens();
    if let Place::Remembered(number) = place {
        for screen in &mut screens {
            screen.name += &format!("-{number}");
        }
    }
    screens
}

/// The setting with the place of the normal window. Private windows and the one for an agent
/// leave nothing behind. They open in the middle of a screen.
pub const PLACE: &str = "window-place";

/// Remembers where the normal window is.
pub struct Spots {
    place: Place,
    store: Store,
    last: Option<Spot>,
}

impl Spots {
    pub fn new(place: Place, store: Store, saved: Option<&String>) -> Self {
        let last = saved.and_then(|text| Spot::read(text));
        Self { place, store, last }
    }

    pub fn last(&self) -> Option<Spot> {
        self.last.clone()
    }

    pub fn follow(mut self, window: Handle, cx: &mut AsyncApp) {
        if matches!(self.place, Place::Fixed(_)) {
            return;
        }
        let (moves, mut moved) = futures::channel::mpsc::unbounded();
        let host = window.update(cx, |view, window, cx| {
            cx.observe_window_bounds(window, move |_, _, _| {
                let _ = moves.unbounded_send(());
            })
            .detach();
            view.host()
        });
        let Ok(host) = host else { return };
        cx.spawn(async move |cx| {
            while moved.next().await.is_some() {
                // Once for a whole movement.
                cx.background_executor().timer(SETTLED).await;
                while moved.try_recv().is_ok() {}
                until_free(window.into(), cx).await;
                let full = window.update(cx, |_, window, _| window.is_fullscreen());
                // It comes back as it was before the full screen, and before it was hidden.
                if full.unwrap_or(true) {
                    continue;
                }
                let Some((edges, screen, maximized)) = native::spot(host) else {
                    continue;
                };
                let all = screens(self.place);
                let Some(screen) = all.iter().find(|it| it.id == screen) else {
                    continue;
                };
                let now = match (&self.last, maximized) {
                    // Maximized on this screen, and as large as before when it is no more.
                    (Some(last), true) => last.maximized_on(screen),
                    (None, true) => {
                        let Some(usual) = open_at(None, &all) else {
                            continue;
                        };
                        Spot::of(usual.edges, true, &usual.screen).maximized_on(screen)
                    }
                    (_, false) => Spot::of(edges, false, screen),
                };
                if self.last.as_ref() != Some(&now) {
                    self.store.save_setting(PLACE, now.write());
                    self.last = Some(now);
                }
            }
        })
        .detach();
    }
}

/// Nobody finds dash any more once this is gone.
pub struct Door(agent::Session);

impl Drop for Door {
    fn drop(&mut self) {
        self.0.end();
    }
}

#[derive(Clone)]
pub struct Windows {
    open: Rc<RefCell<Open>>,
    /// Report what happens in them, for tests.
    status: bool,
    actions: UnboundedSender<Action>,
    downloads_folder: PathBuf,
    notes: PathBuf,
    logins: LoginPlace,
    test_times: TestTimes,
    /// Tests say themselves what is in front, or a film elsewhere would disturb them.
    controlled: bool,
    place: Place,
}

struct Open {
    /// The normal window is number 0.
    list: Vec<(u64, Handle)>,
    /// The native windows of the open ones.
    hosts: HashMap<WindowId, HostWindow>,
    /// How many windows there have been.
    count: u64,
    /// Where another start of dash is heard.
    door: Option<Door>,
}

impl Windows {
    #[allow(
        clippy::too_many_arguments,
        reason = "called once, right after they are made"
    )]
    pub fn new(
        main: Handle,
        status: bool,
        actions: UnboundedSender<Action>,
        downloads_folder: PathBuf,
        notes: PathBuf,
        logins: LoginPlace,
        test_times: TestTimes,
        controlled: bool,
        place: Place,
    ) -> Self {
        let open = Open {
            list: vec![(0, main)],
            hosts: HashMap::new(),
            count: 1,
            door: None,
        };
        Self {
            open: Rc::new(RefCell::new(open)),
            status,
            actions,
            downloads_folder,
            notes,
            logins,
            test_times,
            controlled,
            place,
        }
    }

    fn handles(&self) -> Vec<(u64, Handle)> {
        self.open.borrow().list.clone()
    }

    /// The private window that opened last.
    pub fn last_private(&self) -> Option<Handle> {
        let (number, window) = *self.open.borrow().list.last()?;
        (number > 0).then_some(window)
    }

    /// The normal window, or a private one if that is closed.
    pub fn first(&self) -> Option<Handle> {
        Some(self.open.borrow().list.first()?.1)
    }

    /// Starts dash again, unless that would take private windows with it.
    pub fn restart(&self, from: HostWindow, cx: &mut AsyncApp) {
        let private = self.last_private().is_some();
        for (_, window) in self.handles() {
            let _ = window.update(cx, |view, window, cx| {
                if view.host() == from {
                    view.restart(private, window, cx);
                }
            });
        }
    }

    /// Waits until GPUI can be used. See [`until_free`].
    pub async fn until_free(&self, cx: &mut AsyncApp) {
        if let Some(window) = self.first() {
            until_free(window.into(), cx).await;
        }
    }

    /// Ends dash with the last window. Call once, with the first one open.
    pub fn watch(&self, cx: &mut App) {
        let open = self.open.clone();
        let actions = self.actions.clone();
        cx.on_window_closed(move |cx, closed| {
            // Popups are windows too, and do not count.
            let mut open = open.borrow_mut();
            if let Some(host) = open.hosts.remove(&closed) {
                // The receiver is gone only while the app is closing.
                let _ = actions.unbounded_send(Action::Engine(EngineCommand::WindowClosed(host)));
            }
            let at = open
                .list
                .iter()
                .position(|(_, window)| window.window_id() == closed);
            let Some(at) = at else { return };
            let (number, _) = open.list.remove(at);
            if open.list.is_empty() {
                open.door = None;
                cx.quit();
            } else if number == 0 {
                // They go with it, but may ask about unsaved text first.
                for (_, window) in open.list.clone() {
                    cx.spawn(async move |cx| {
                        until_free(window.into(), cx).await;
                        let _ = window.update(cx, |view, window, cx| view.quit(window, cx));
                    })
                    .detach();
                }
            }
        })
        .detach();
        if let Some(window) = self.first() {
            self.report(window, cx);
        }
        let (sender, mut told) = futures::channel::mpsc::unbounded();
        messages::report_to(sender);
        let windows = self.clone();
        cx.spawn(async move |cx| {
            while let Some(told) = told.next().await {
                windows.until_free(cx).await;
                for (_, window) in windows.handles() {
                    // It fails only if the window has just closed.
                    let _ = window.update(cx, |view, window, cx| match told {
                        messages::Told::Ends(host) if view.host() == host => {
                            view.session_ends(window, cx);
                        }
                        messages::Told::PageHasKeyboard(host) if view.host() == host => {
                            view.page_has_keyboard(window, cx);
                        }
                        messages::Told::SideButton(host, forward) if view.host() == host => {
                            view.side_button(forward, window, cx);
                        }
                        messages::Told::VideoKey(host, turn, which) if view.host() == host => {
                            view.video_key(turn, which);
                        }
                        messages::Told::VideoKeys(host, turn, taken) if view.host() == host => {
                            view.video_keys_answered(turn, taken, window, cx);
                        }
                        messages::Told::Ends(_)
                        | messages::Told::VideoKey(..)
                        | messages::Told::VideoKeys(..)
                        | messages::Told::PageHasKeyboard(_)
                        | messages::Told::SideButton(..) => {}
                        messages::Told::Locked => view.pc_locked(cx),
                    });
                }
            }
        })
        .detach();
    }

    /// Hears when dash is started once more. Only addresses of the web come in this way, and no
    /// options.
    pub fn keep_door(&self, profile: &Path, cx: &mut AsyncApp) {
        let (sender, mut knocks) = futures::channel::mpsc::unbounded::<agent::Knock>();
        let door = agent::keep_door(profile, move |knock| {
            // Without a window it is dropped, and the other dash hears that.
            let _ = sender.unbounded_send(knock);
        });
        let door = match door {
            Ok(door) => Door(door),
            Err(error) => {
                tracing::error!(%error, "a second start of dash will find nobody");
                return;
            }
        };
        let windows = self.clone();
        cx.spawn(async move |cx| {
            while let Some(knock) = knocks.next().await {
                windows.until_free(cx).await;
                let done = windows.answer_door(knock.address, cx);
                let _ = knock.done.send(done);
            }
        })
        .detach();
        self.open.borrow_mut().door = Some(door);
    }

    fn answer_door(&self, address: Option<String>, cx: &mut AsyncApp) -> bool {
        let list = self.handles();
        let main = list.iter().find(|&&(number, _)| number == 0);
        // The private windows close with it, and one of them may still ask something. But what
        // comes from another program never gets into one.
        let Some(&(_, window)) = main.or(list.last().filter(|_| address.is_none())) else {
            return false;
        };
        if address.as_deref().is_some_and(|it| !is_web_address(it)) {
            tracing::warn!("another program wanted to open something that is no web address");
            return false;
        }
        let shown = window.update(cx, |view, window, cx| {
            // Then the other dash waits, and starts when this one has gone.
            if view.is_ending() {
                return None;
            }
            if let Some(address) = address {
                view.open_from_outside(address, window, cx);
            }
            Some(view.host())
        });
        let Ok(Some(host)) = shown else { return false };
        self.actions
            .unbounded_send(Action::ComeToFront(host))
            .is_ok()
    }

    fn report(&self, window: Handle, cx: &mut App) {
        if let Ok(view) = window.entity(cx) {
            let host = view.read(cx).host();
            self.open
                .borrow_mut()
                .hosts
                .insert(window.window_id(), host);
            messages::watch(host);
        }
        if self.status
            && let Ok(view) = window.entity(cx)
        {
            cx.subscribe(&view, |view, event, cx| {
                if matches!(event, ui::BrowserEvent::Moved) {
                    control::watched(view.read(cx).motion_seen());
                }
                if matches!(event, ui::BrowserEvent::Budget) {
                    control::say(&format!("budget {}", view.read(cx).describe_budget()));
                }
                control::report(event);
            })
            .detach();
        }
    }

    /// On the screen where the window `from` is, because that is where the user looks.
    pub fn open_private(
        &self,
        from: HostWindow,
        settings: HashMap<String, String>,
        url: Option<String>,
        cx: &mut AsyncApp,
    ) {
        let number = {
            let mut open = self.open.borrow_mut();
            open.count += 1;
            open.count - 1
        };
        let startup = Startup {
            actions: self.actions.clone(),
            store: Store::nothing(),
            saved: Saved {
                settings,
                ..Default::default()
            },
            private: true,
            first_id: number * NUMBERS + 1,
            urls: url.into_iter().collect(),
            reduced_motion: native::reduced_motion(),
            downloads_folder: self.downloads_folder.clone(),
            notes: self.notes.clone(),
            blocker: Default::default(),
            updates: None,
            browsers: None,
            scratch: Default::default(),
            logins: self.logins.clone(),
            test_times: self.test_times,
            ram_mb: native::ram_mb(),
        };
        let place = self.place;
        let here = native::spot(from).and_then(|(_, screen, _)| {
            let screens = screens(place);
            let screen = screens.iter().find(|it| it.id == screen)?;
            Some(Spot::usual_on(screen))
        });
        let opened = cx.update(|cx| {
            cx.open_window(look(cx, place, here), move |window, cx| {
                cx.new(|cx| BrowserWindow::new(startup, window, cx))
            })
        });
        let this = self.clone();
        cx.spawn(async move |cx| match opened.await {
            Ok(window) => {
                this.open.borrow_mut().list.push((number, window));
                until_free(window.into(), cx).await;
                cx.update(|cx| this.report(window, cx));
                tick(window, this.controlled, cx);
                if this.status {
                    control::say("private window");
                }
            }
            Err(error) => tracing::error!(%error, "the private window did not open"),
        })
        .detach();
    }

    /// Call after `until_free`.
    pub fn pass_on(&self, event: EngineEvent, cx: &mut AsyncApp) {
        let owner = event.view().map(|view| owner(view.0));
        for (number, window) in self.handles() {
            if owner.is_none_or(|owner| owner == number) {
                let event = event.clone();
                // It fails only if the window has just closed.
                let _ = window.update(cx, |view, window, cx| {
                    view.handle_event(event, window, cx);
                    view.refresh_tab_menu(window, cx);
                });
            }
        }
    }
}

/// The number of the window that a page or a hidden page belongs to.
fn owner(view: u64) -> u64 {
    (view % HELPERS) / NUMBERS
}

/// Follows the colors, transparency and high contrast of Windows. Returns whether it has changed.
pub fn read_colors() -> bool {
    let look = ui::set_system_look(native::system_look());
    ui::set_high_contrast(control::pretended_colors().or_else(native::high_contrast)) || look
}

pub fn tick(window: Handle, controlled: bool, cx: &AsyncApp) {
    let start = Instant::now();
    let mut watch = Watch::default();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(TICK).await;
            until_free(window.into(), cx).await;
            let low_memory = native::memory_is_low() || control::pretends_low_memory();
            let pulse = Pulse {
                now: start.elapsed(),
                low_memory,
                reduced_motion: native::reduced_motion(),
                hour: native::hour(),
                left_alone: native::left_alone(),
                in_front: if controlled {
                    control::pretended_game()
                } else {
                    watch.look()
                },
            };
            let updated = window.update(cx, |view, window, cx| {
                if read_colors() {
                    cx.refresh_windows();
                }
                view.tick(pulse, window, cx);
                view.refresh_tab_menu(window, cx);
            });
            if updated.is_err() {
                return;
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_find_their_window() {
        assert_eq!(owner(1), 0);
        assert_eq!(owner(NUMBERS - 1), 0);
        assert_eq!(owner(3 * NUMBERS + 7), 3);
        assert_eq!(owner(HELPERS), 0);
        assert_eq!(owner(HELPERS + 2 * NUMBERS + 1), 2);
    }
}
