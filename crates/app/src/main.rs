#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod again;
mod agent;
mod child;
mod control;
mod early;
mod for_tests;
mod games;
mod messages;
mod native;
mod options;
mod place;
mod scenario;
mod updates;
mod windows;

use std::{
    cell::RefCell,
    collections::VecDeque,
    fs::{File, TryLockError},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, bail};
use engine::{
    BrowserEngine, EngineCommand, EngineEvent, EngineOptions, ViewCommand, WebView2Engine,
};
use futures::{StreamExt, channel::mpsc};
use gpui::{App, AppContext};
use storage::{Saved, Storage};
use tracing_appender::non_blocking::WorkerGuard;
use ui::{Action, BlockerFiles, BrowserWindow, Icons, Startup, UpdatePlace};

use crate::{
    options::Options,
    scenario::Scenario,
    updates::Updates,
    windows::{Spots, Windows},
};

/// After this long, a crash is not blamed on the tabs that were restored.
const STABLE_AFTER: Duration = Duration::from_secs(30);
/// How often dash tries to delete what private windows left, and the time between.
const LEFT_TRIES: u32 = 10;
const LEFT_WAIT: Duration = Duration::from_secs(1);
/// So long another dash with the same profile has to answer, or to end.
const OTHER_LIMIT: Duration = Duration::from_secs(15);

fn main() -> Result<()> {
    clear_engine_overrides();
    native::load_only_from_windows();
    let result = run();
    // Nothing of this one holds the profile any more.
    if let Ok(updates) = &result {
        again::start_if_wanted(updates.as_ref());
    }
    // A test would wait for the box forever.
    let is_test = std::env::args().any(|it| it == "--control");
    if let Err(error) = &result
        && !is_test
    {
        native::show_startup_error(&startup_words(error));
    }
    result.map(drop)
}

/// What the user reads if no window opens.
fn startup_words(error: &anyhow::Error) -> String {
    match error.is::<options::IsFile>() {
        // Nothing went wrong, and dash may even be open.
        true => error.to_string(),
        false => format!("dash could not start.\n\n{error:#}"),
    }
}

/// Returns what an update needs once dash has ended.
fn run() -> Result<Option<Updates>> {
    let default_profile = std::env::var_os("LOCALAPPDATA")
        .map(|folder| Path::new(&folder).join("dash").join("prototype"));
    let mut args = std::env::args().skip(1).peekable();
    let agents = || Some(default_profile.as_ref()?.parent()?.to_owned());
    match args.peek().map(String::as_str) {
        // A process with few rights, which only makes a film. See `video::apart`.
        Some(video::apart::ARGUMENT) => {
            let folder = std::env::args_os().nth(2).unwrap_or_default();
            std::process::exit(video::apart::run(Path::new(&folder)));
        }
        Some("--agent") => return agent::run_window(args.skip(1), agents()).map(|()| None),
        Some("--agent-bridge") => {
            return agent::run_bridge(args.skip(1), agents()).map(|()| None);
        }
        _ => {}
    }
    let driver = early::Driver::load();
    let is_usual = |folder: &Path| Some(folder) == default_profile.as_deref();
    let options = Options::parse(args, default_profile.clone())?;
    // Never by accident in someone's hands.
    anyhow::ensure!(
        options.control || !ui::HTTP_FOR_TESTS,
        "this build of dash is only for tests"
    );
    if options.keyboard {
        native::use_own_desktop();
    }
    if options.control {
        for_tests::check(&options.profile_dir, &own_folders())?;
    }
    let other = (!is_usual(&options.profile_dir)).then(|| options.profile_dir.clone());
    let _log_guard = start_logging(&options.profile_dir)?;
    let Some(_profile_lock) = lock_or_knock(&options)? else {
        return Ok(None);
    };
    let updates = Updates::new(&options, other.is_none())?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "dash started");

    let (storage, saved) = Storage::open(options.profile_dir.join("dash.db"))
        .context("dash could not open its saved data")?;
    end_private_downloads(options.profile_dir.join("downloads"));
    let (event_sender, events) = mpsc::unbounded();
    let engine = WebView2Engine::new(
        EngineOptions {
            profile_dir: options.profile_dir.join("engine"),
            probe_requests: options.probe_requests,
            graphics_card: ui::graphics_card_wanted(|name| saved.settings.get(name).cloned()),
            fake_devices: options.fake_devices,
            mute: options.mute,
            download_dir: options.download_dir.clone(),
            claims_key: ui::claims_key,
            guarded: false,
            names: Default::default(),
            quiet: options.place.is_quiet(),
        },
        event_sender,
    );
    // It takes its time, and the window as well. Neither waits for the other.
    if ui::opens_a_page(&saved, &options.tabs) {
        driver.head_start();
        engine.warm_up();
    }
    let place = updates.as_ref().map(Updates::for_window);
    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx| {
            driver.give_up_later(cx.background_executor());
            start(options, other, place, storage, saved, engine, events, cx);
        });
    Ok(updates)
}

/// Deletes what private windows had not finished when dash ended without closing them.
fn end_private_downloads(notes: PathBuf) {
    // Now, before a new private window can add its own.
    let mut left = storage::private_notes(&notes);
    if left.is_empty() {
        return;
    }
    tracing::info!(count = left.len(), "private downloads were cut off");
    let clean = move || {
        // The engine of the last time may need a moment to end.
        for _ in 0..LEFT_TRIES {
            if storage::drop_private(&notes, &left, &ui::folders_by_kind()) == 0 {
                return;
            }
            left.retain(|number| storage::has_private_note(&notes, number));
            std::thread::sleep(LEFT_WAIT);
        }
        tracing::warn!(count = left.len(), "private parts wait for the next start");
    };
    let thread = std::thread::Builder::new().name("private leftovers".into());
    if let Err(error) = thread.spawn(clean) {
        tracing::error!(%error, "private downloads wait for the next start");
    }
}

/// Where the user's own profile is. A test can change the variable, but not what Windows says.
fn own_folders() -> Vec<PathBuf> {
    let from_variable = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let all = from_variable.into_iter().chain(native::local_folder());
    all.map(|folder| folder.join("dash")).collect()
}

/// Another dash with this profile gets what this one was started for: to be in front, or to open
/// an address. Nothing else is passed on. `None` once that is done.
fn lock_or_knock(options: &Options) -> Result<Option<File>> {
    let end = Instant::now() + OTHER_LIMIT;
    // Each address on its own, like the link that it is.
    let addresses = options.tabs.iter().map(|it| Some(it.as_str()));
    let mut asked: VecDeque<_> = addresses.collect();
    if asked.is_empty() {
        asked.push_back(None);
    }
    loop {
        let locked = lock_profile(&options.profile_dir);
        let is_open = locked.as_ref().is_err_and(|it| it.is::<AlreadyOpen>());
        // Tests want to know.
        if !is_open || options.control {
            return locked.map(Some);
        }
        let Some(next) = asked.front() else {
            return Ok(None);
        };
        match ::agent::knock(&options.profile_dir, *next) {
            Ok(()) => {
                asked.pop_front();
            }
            // It may just be opening, or about to close.
            Err(error) if Instant::now() > end => {
                tracing::warn!(%error, "the other dash does not answer");
                bail!("dash is already open, but it does not answer. Look for its window first.");
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

#[derive(Debug)]
struct AlreadyOpen;

impl std::fmt::Display for AlreadyOpen {
    fn fmt(&self, to: &mut std::fmt::Formatter) -> std::fmt::Result {
        to.write_str("dash is already running.")
    }
}

impl std::error::Error for AlreadyOpen {}

/// Two copies of dash would overwrite each other's session. Windows releases the
/// lock when the process ends, even after a crash.
fn lock_profile(profile_dir: &Path) -> Result<File> {
    let file = File::create(profile_dir.join("lock")).context("could not use the profile")?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(AlreadyOpen.into()),
        Err(TryLockError::Error(error)) => Err(error).context("could not lock the profile"),
    }
}

/// Environment variables can add engine flags, including ones that weaken the
/// sandbox. dash never uses them.
fn clear_engine_overrides() {
    let names: Vec<_> = std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| is_engine_override(&name.to_string_lossy()))
        .collect();
    for name in names {
        // SAFETY: Runs first in `main`, before any other thread exists.
        unsafe { std::env::remove_var(name) };
    }
}

/// Windows does not care about capital letters in these names, so neither may this.
fn is_engine_override(name: &str) -> bool {
    name.to_ascii_uppercase().starts_with("WEBVIEW2_")
}

fn start_logging(profile_dir: &Path) -> Result<WorkerGuard> {
    let folder = profile_dir.join("logs");
    std::fs::create_dir_all(&folder).context("could not create the log folder")?;
    let file = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("dash")
        .filename_suffix("log")
        .max_log_files(7)
        .build(folder)?;
    let (writer, guard) = tracing_appender::non_blocking(file);
    tracing_subscriber::fmt()
        .with_writer(writer)
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .init();
    Ok(guard)
}

/// `other` is the profile if it is not the usual one.
#[expect(
    clippy::too_many_arguments,
    reason = "called once, with what `run` has made"
)]
fn start(
    options: Options,
    other: Option<PathBuf>,
    updates: Option<UpdatePlace>,
    storage: Storage,
    saved: Saved,
    engine: WebView2Engine,
    mut events: mpsc::UnboundedReceiver<EngineEvent>,
    cx: &mut App,
) {
    ui::init(cx);
    let (action_sender, mut actions) = mpsc::unbounded::<Action>();

    let download_dir = options.download_dir.clone();
    let browsers = options.browsers();
    let blocker = BlockerFiles::find(&options.profile_dir);
    let engine = Rc::new(RefCell::new(Some(engine)));

    let store = storage.store();
    cx.spawn({
        let store = store.clone();
        let timer = cx.background_executor().timer(STABLE_AFTER);
        async move |_| {
            timer.await;
            store.mark_stable();
        }
    })
    .detach();

    let profile_dir = options.profile_dir.clone();
    let mut storage = Some(storage);
    let runs_actions = engine.clone();
    cx.on_app_quit(move |_| {
        // Closing the views lets the engine finish writing its profile.
        drop(engine.borrow_mut().take());
        if let Some(storage) = storage.take() {
            storage.close();
        }
        async {}
    })
    .detach();

    windows::read_colors();
    let downloads_folder = download_dir.unwrap_or_else(native::downloads_folder);
    let logins = ui::LoginPlace::new(&options.profile_dir, options.control);
    let notes = options.profile_dir.join("downloads");
    let mut scenario = Scenario::new(options.status, options.background, options.tabs.len());
    let scenario_actions = action_sender.clone();
    let private_actions = action_sender.clone();
    let spots = Spots::new(
        options.place,
        store.clone(),
        saved.settings.get(windows::PLACE),
    );
    let startup = Startup {
        actions: action_sender,
        store,
        saved,
        private: false,
        first_id: 1,
        urls: options.tabs,
        reduced_motion: native::reduced_motion(),
        downloads_folder: downloads_folder.clone(),
        blocker,
        updates,
        browsers,
        notes: notes.clone(),
        scratch: options.profile_dir.clone(),
        logins: logins.clone(),
        test_times: options.test_times,
        ram_mb: native::ram_mb(),
    };
    let (status, control) = (options.status, options.control);
    let place = options.place;
    let opened = cx.open_window(windows::look(cx, place, spots.last()), move |window, cx| {
        cx.new(|cx| BrowserWindow::new(startup, window, cx))
    });

    cx.spawn(async move |cx| {
        let main_window = match opened.await {
            Ok(window) => window,
            Err(error) => {
                tracing::error!(%error, "the main window did not open");
                cx.update(|cx| cx.quit());
                return;
            }
        };
        let windows = Windows::new(
            main_window,
            status,
            private_actions,
            downloads_folder,
            notes,
            logins,
            options.test_times,
            options.control,
            place,
        );
        let used = profile_dir.clone();
        cx.spawn(async move |cx| {
            // Comes back only if the thread of the window still answers.
            cx.background_executor().timer(updates::ANSWERS).await;
            let background = cx.background_executor().clone();
            let after = background.timer(STABLE_AFTER);
            background
                .spawn(async move {
                    updates::say_started(&used);
                    after.await;
                    updates::tidy(&used);
                })
                .await;
        })
        .detach();
        cx.update(|cx| windows.watch(cx));
        windows.keep_door(&profile_dir, cx);
        spots.follow(main_window, cx);
        // Runs actions outside any GPUI update, because native calls can send
        // messages straight back to GPUI's window procedure.
        let opener = windows.clone();
        cx.spawn(async move |cx| {
            while let Some(action) = actions.next().await {
                opener.until_free(cx).await;
                if let Action::OpenPrivate(from, settings, url) = action {
                    opener.open_private(from, settings, url, cx);
                    continue;
                }
                if let Action::AskRestart(host) = action {
                    opener.restart(host, cx);
                    continue;
                }
                if let Action::OpenAgent(settings) = action {
                    if let Err(error) = agent::open(&settings, other.as_deref(), place) {
                        tracing::error!(%error, "no agent window");
                    }
                    continue;
                }
                if let Some(engine) = runs_actions.borrow().as_ref() {
                    run_action(engine, action);
                }
            }
        })
        .detach();
        scenario.report("window");
        windows::tick(main_window, options.control, cx);
        if control {
            control::listen(windows.clone(), cx);
        }

        while let Some(event) = events.next().await {
            let step = scenario.observe(&event);
            windows.until_free(cx).await;
            if matches!(event, EngineEvent::EngineFailed(_)) {
                // Once, and before any window asks for a new page.
                let reset = Action::Engine(EngineCommand::Reset);
                let _ = scenario_actions.unbounded_send(reset);
            }
            if event.lets_pages_go() {
                let go = Action::Engine(EngineCommand::LetPagesGo);
                let _ = scenario_actions.unbounded_send(go);
            }
            if let Some(id) = event.may_be_astray() {
                let correct = EngineCommand::View(id, ViewCommand::CorrectPlace);
                let _ = scenario_actions.unbounded_send(Action::Engine(correct));
            }
            windows.pass_on(event, cx);
            for command in step.now {
                let _ = scenario_actions.unbounded_send(Action::Engine(command));
            }
            if let Some((delay, commands)) = step.later {
                let actions = scenario_actions.clone();
                let timer = cx.background_executor().timer(delay);
                cx.spawn(async move |_| {
                    timer.await;
                    for command in commands {
                        let _ = actions.unbounded_send(Action::Engine(command));
                    }
                })
                .detach();
            }
        }
    })
    .detach();
}

fn run_action(engine: &impl BrowserEngine, action: Action) {
    let result = match action {
        // Handled before this.
        Action::OpenPrivate(..)
        | Action::OpenAgent(_)
        | Action::EndAgentSession
        | Action::AskRestart(_) => Ok(()),
        Action::StartAgain => {
            again::wanted(false);
            Ok(())
        }
        Action::Install => {
            again::wanted(true);
            Ok(())
        }
        Action::Flash(window) => {
            native::flash(window);
            Ok(())
        }
        Action::VideoKeys { window, turn, keys } => {
            messages::video_keys(window, turn, keys);
            Ok(())
        }
        Action::Engine(command) => {
            engine.execute(command);
            Ok(())
        }
        Action::FocusHost(window) => native::focus(window),
        Action::KeyboardBack { window, .. } if native::is_elsewhere_in_dash(window) => Ok(()),
        Action::KeyboardBack { window, page } => match page {
            Some(page) => {
                engine.execute(EngineCommand::View(page, ViewCommand::Focus));
                Ok(())
            }
            None => native::focus(window),
        },
        Action::AdoptPopup { popup, owner } => native::adopt_popup(popup, owner),
        Action::PlacePopup { popup, owner, rect } => native::place_popup(popup, owner, rect),
        Action::HidePopup(window) => {
            native::hide(window);
            Ok(())
        }
        Action::ComeToFront(window) => {
            native::come_to_front(window);
            Ok(())
        }
        Action::Frame {
            window,
            dark,
            colors,
            glass,
        } => native::frame(window, dark, colors, glass),
        Action::ReleaseSession(window) => messages::release(window),
        Action::OpenFile(path) => {
            native::in_background(move || native::open_file(&path));
            Ok(())
        }
        // A test must not start a mail program on the desktop of the user.
        Action::OpenProgram(url) if std::env::args().any(|it| it == "--control") => {
            control::say(&format!("program {url}"));
            Ok(())
        }
        Action::OpenProgram(url) => {
            native::in_background(move || native::open_program(&url));
            Ok(())
        }
        Action::ShowInFolder(path) => {
            native::in_background(move || native::show_in_folder(&path));
            Ok(())
        }
    };
    if let Err(error) = result {
        tracing::warn!(%error, "a window operation failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_spelling_of_an_engine_flag_gets_through() {
        for name in [
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            "webview2_additional_browser_arguments",
            "WebView2_User_Data_Folder",
        ] {
            assert!(is_engine_override(name));
        }
        assert!(!is_engine_override("PATH"));
    }
}
