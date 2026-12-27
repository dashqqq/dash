//! `dash --agent`: the window for an agent, as a program and a profile of its own, and
//! `dash --agent-bridge`, which the agent itself starts. See `docs/AGENT.md`.

use std::{
    cell::RefCell,
    collections::HashMap,
    fs::File,
    net::IpAddr,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    time::Duration,
};

use anyhow::{Context, Result, bail, ensure};
use engine::{EngineCommand, EngineOptions, ViewCommand, WebView2Engine};
use futures::{StreamExt, channel::mpsc};
use gpui::{App, AppContext};
use ui::{Action, AgentStartup, AgentWindow, Icons, PASSED_ON, until_free};

use crate::{control, native, options::Place, run_action, windows};

/// A folder of our own below the one that was asked for, because it is deleted.
const FOLDER: &str = "agent";
const DETACHED_PROCESS: u32 = 0x8;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct AgentOptions {
    folder: PathBuf,
    settings: Vec<(String, String)>,
    control: bool,
    downloads: Option<PathBuf>,
    place: Place,
    /// Where some names lead. Only for tests.
    names: HashMap<String, IpAddr>,
}

/// The rest of the command line after `--agent` or `--agent-bridge`.
fn parse(
    args: impl IntoIterator<Item = String>,
    default_folder: Option<PathBuf>,
) -> Result<AgentOptions> {
    let mut options = AgentOptions::default();
    let mut folder = default_folder;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().with_context(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--profile" => folder = Some(value()?.into()),
            "--set" => {
                let (name, value) = (value()?, value()?);
                // Only looks. Nothing about the user comes in here.
                ensure!(PASSED_ON.contains(&name.as_str()), "unknown setting {name}");
                options.settings.push((name, value));
            }
            "--control" => options.control = true,
            "--name" => {
                ensure!(options.control, "only for tests");
                options.names.insert(value()?, value()?.parse()?);
            }
            "--downloads" => options.downloads = Some(value()?.into()),
            "--at" => options.place = Place::parse(&value()?)?,
            "--remember" => {
                options.place = Place::Remembered(value()?.parse().context("not a number")?);
            }
            _ => bail!("unknown option {arg}"),
        }
    }
    options.folder = folder
        .context("LOCALAPPDATA is not set; use --profile")?
        .join(FOLDER);
    Ok(options)
}

/// Starts the window beside this one. It lives on when this one is closed.
pub fn open(settings: &[(String, String)], profile: Option<&Path>, place: Place) -> Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command.arg("--agent");
    if let Some(profile) = profile {
        command.arg("--profile").arg(profile);
    }
    command.args(place.to_args());
    for (name, value) in settings {
        command.args(["--set", name, value]);
    }
    let nothing = Stdio::null;
    command
        .stdin(nothing())
        .stdout(nothing())
        .stderr(nothing())
        .creation_flags(DETACHED_PROCESS)
        .spawn()
        .context("the agent window did not open")?;
    Ok(())
}

pub fn run_bridge(
    args: impl IntoIterator<Item = String>,
    default_folder: Option<PathBuf>,
) -> Result<()> {
    agent::bridge(&parse(args, default_folder)?.folder)
}

pub fn run_window(
    args: impl IntoIterator<Item = String>,
    default_folder: Option<PathBuf>,
) -> Result<()> {
    let is_usual = default_folder.clone();
    let options = parse(args, default_folder)?;
    let folder = options.folder.clone();
    if options.control {
        let profile = folder.parent().context("no profile")?;
        crate::for_tests::check(profile, &crate::own_folders())?;
    }
    ensure!(
        is_ours(&folder),
        "The folder \"{}\" holds other files, which dash would delete. Choose another one.",
        folder.display()
    );
    std::fs::create_dir_all(&folder).context("could not create the folder of the agent")?;
    let lock = lock(&folder)?;
    // What a crash or a power cut has left.
    clean(&folder, 1);
    let logs = crate::start_logging(&folder)?;
    let is_usual = is_usual.is_some_and(|usual| usual.join(FOLDER) == folder);
    let result = show(options, is_usual);
    drop(logs);
    // The engine needs a moment to let go of its files.
    clean(&folder, 40);
    drop(lock);
    let _ = std::fs::remove_file(folder.join("lock"));
    let _ = std::fs::remove_dir(&folder);
    result
}

fn lock(folder: &Path) -> Result<File> {
    crate::lock_profile(folder).map_err(|error| {
        if error.to_string().contains("already running") {
            anyhow::anyhow!("The agent window is already open.")
        } else {
            error
        }
    })
}

/// Whether nothing is in it that an agent's window has not made. Everything in it is deleted.
fn is_ours(folder: &Path) -> bool {
    const MADE: [&str; 4] = ["engine", "lock", "logs", "session.json"];
    let Ok(entries) = std::fs::read_dir(folder) else {
        return true;
    };
    entries.flatten().all(|entry| {
        let name = entry.file_name();
        MADE.iter().any(|made| name.eq_ignore_ascii_case(made))
    })
}

/// Deletes everything of the last session.
fn clean(folder: &Path, tries: u32) {
    for attempt in 0..tries {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        let mut left = false;
        for entry in entries.flatten() {
            if entry.file_name() == "lock" {
                continue;
            }
            let path = entry.path();
            // A link is removed, never followed.
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            let gone = if is_folder {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            left |= gone.is_err() && path.exists();
        }
        if !left {
            return;
        }
        if attempt + 1 < tries {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

fn show(options: AgentOptions, is_usual: bool) -> Result<()> {
    let session = agent::Session::new(&options.folder)?;
    let ends = session.clone();
    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx| start(options, session, is_usual, cx));
    ends.end();
    Ok(())
}

/// What the user runs once.
fn connect_command(options: &AgentOptions, is_usual: bool) -> String {
    let exe = std::env::current_exe().unwrap_or_else(|_| "dash.exe".into());
    let mut command = format!(
        "claude mcp add dash -- \"{}\" --agent-bridge",
        exe.display()
    );
    if !is_usual && let Some(folder) = options.folder.parent() {
        command += &format!(" --profile \"{}\"", folder.display());
    }
    command
}

fn start(options: AgentOptions, session: agent::Session, is_usual: bool, cx: &mut App) {
    ui::init(cx);
    let (action_sender, mut actions) = mpsc::unbounded::<Action>();
    let to_engine = action_sender.clone();
    let (event_sender, mut events) = mpsc::unbounded();
    let (call_sender, mut calls) = mpsc::unbounded();
    let engine = WebView2Engine::new(
        EngineOptions {
            profile_dir: options.folder.join("engine"),
            probe_requests: false,
            graphics_card: ui::graphics_card_wanted(|name| {
                let mut settings = options.settings.iter();
                Some(settings.find(|(known, _)| known == name)?.1.clone())
            }),
            fake_devices: false,
            mute: options.control,
            download_dir: options.downloads.clone(),
            claims_key: |_| false,
            guarded: true,
            names: options.names.clone(),
            quiet: options.place.is_quiet(),
        },
        event_sender,
    );
    let engine = Rc::new(RefCell::new(Some(engine)));
    let runs = engine.clone();
    let ends = session.clone();
    cx.on_app_quit(move |_| {
        ends.end();
        drop(engine.borrow_mut().take());
        async {}
    })
    .detach();
    cx.on_window_closed(|cx, _| cx.quit()).detach();

    windows::read_colors();

    let startup = AgentStartup {
        actions: action_sender,
        settings: options.settings.iter().cloned().collect(),
        reduced_motion: native::reduced_motion(),
        command: connect_command(&options, is_usual),
    };
    let mut look = windows::look(cx, options.place, None);
    if let Some(titlebar) = &mut look.titlebar {
        titlebar.title = Some("dash, agent window".into());
    }
    let opened = cx.open_window(look, move |window, cx| {
        cx.new(|cx| AgentWindow::new(startup, window, cx))
    });

    cx.spawn(async move |cx| {
        let window = match opened.await {
            Ok(window) => window,
            Err(error) => {
                tracing::error!(%error, "the agent window did not open");
                cx.update(|cx| cx.quit());
                return;
            }
        };
        let served = agent::serve(&session, move |event| {
            let _ = call_sender.unbounded_send(event);
        });
        if let Err(error) = served {
            tracing::error!(%error, "no agent can come");
        }
        cx.spawn(async move |cx| {
            while let Some(action) = actions.next().await {
                until_free(window.into(), cx).await;
                match action {
                    Action::EndAgentSession => session.end(),
                    action => {
                        if let Some(engine) = runs.borrow().as_ref() {
                            run_action(engine, action);
                        }
                    }
                }
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            while let Some(call) = calls.next().await {
                until_free(window.into(), cx).await;
                let _ = window.update(cx, |view, window, cx| view.agent_event(call, window, cx));
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(windows::TICK).await;
                until_free(window.into(), cx).await;
                let still = native::reduced_motion();
                let updated = window.update(cx, |view, window, cx| {
                    if windows::read_colors() {
                        cx.refresh_windows();
                    }
                    view.tick(still, window, cx);
                });
                if updated.is_err() {
                    return;
                }
            }
        })
        .detach();
        if options.control {
            control::listen_agent(window, cx);
        }
        while let Some(event) = events.next().await {
            until_free(window.into(), cx).await;
            if let Some(id) = event.may_be_astray() {
                let correct = EngineCommand::View(id, ViewCommand::CorrectPlace);
                let _ = to_engine.unbounded_send(Action::Engine(correct));
            }
            let _ = window.update(cx, |view, window, cx| view.handle_event(event, window, cx));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<AgentOptions> {
        parse(args.iter().map(|&arg| arg.into()), Some("p".into()))
    }

    #[test]
    fn only_looks_are_passed_on() {
        let options = read(&["--set", "look", "dusk", "--set", "name-cat", "A b"]).unwrap();
        assert_eq!(options.folder, Path::new("p").join("agent"));
        assert_eq!(options.settings.len(), 2);
        for bad in [
            &["--set", "logins", "x"][..],
            &["--set", "look"],
            &["--tab", "https://a.example"],
            &["--fake-devices"],
            &["--name", "a.example", "127.0.0.1"],
        ] {
            assert!(read(bad).is_err());
        }
    }

    #[test]
    fn a_folder_with_other_files_is_left_alone() {
        let folder = std::env::temp_dir().join(format!("dash-ours-{}", std::process::id()));
        assert!(is_ours(&folder));
        std::fs::create_dir_all(folder.join("engine")).unwrap();
        std::fs::write(folder.join("session.json"), "x").unwrap();
        assert!(is_ours(&folder));
        std::fs::write(folder.join("letter.docx"), "x").unwrap();
        assert!(!is_ours(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn everything_but_the_lock_is_deleted() {
        let folder = std::env::temp_dir().join(format!("dash-agent-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("engine/a")).unwrap();
        for file in ["lock", "session.json", "engine/a/b"] {
            std::fs::write(folder.join(file), "x").unwrap();
        }
        clean(&folder, 1);
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().collect();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].file_name(), "lock");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
