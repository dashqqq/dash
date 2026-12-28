//! Installs dash for the current Windows account, with a window, or without one (`--silent`).

#![windows_subsystem = "windows"]

use std::{process::ExitCode, sync::atomic::AtomicBool};

use setup::{
    Trouble, VERSION, engine, folder_from,
    installer::{Installer, Step, World, put},
    only_one,
    pack::Packed,
    window::Window,
    write_all,
};

/// The files of dash, put in when the release is packed.
const PAYLOAD: &[Packed] = include!(concat!(env!("OUT_DIR"), "/payload.rs"));

const HELP: &str = "dash-setup [--silent] [--after-dash] [--folder=C:\\some\\folder] [--desktop] [--no-start-menu]
Ends with 0: installed, 1: failed, 2: dash is open, 3: installed, but Microsoft WebView2 is missing.";

fn main() -> ExitCode {
    setup::load_only_from_windows();
    let world = World {
        files: PAYLOAD,
        write: write_all,
        has_engine: engine::is_there,
        engine_address: engine::INSTALLER,
    };
    let Some(_one) = only_one() else {
        return failed(&Trouble::Other(
            "dash is being installed or removed already.".into(),
        ));
    };
    setup::tidy();
    let mut installer = match Installer::new(world) {
        Ok(installer) => installer,
        Err(trouble) => return failed(&trouble),
    };
    let (mut silent, mut after_dash) = (false, false);
    for word in std::env::args().skip(1) {
        match word.as_str() {
            "--silent" | "/S" => silent = true,
            // dash has started this, has asked the user, and is closing.
            "--after-dash" => after_dash = true,
            "--desktop" => installer.wishes.desktop = true,
            "--no-start-menu" => installer.wishes.start_menu = false,
            _ if word.starts_with("--folder=") => {
                let folder = match folder_from(&word["--folder=".len()..]) {
                    Ok(folder) => folder,
                    Err(trouble) => return failed(&trouble),
                };
                // An installed dash stays where it is.
                if installer.found.is_none() {
                    installer.wishes.folder = folder;
                }
            }
            _ => {
                eprintln!("{HELP}");
                return ExitCode::from(1);
            }
        }
    }
    if silent {
        return match put(
            &world,
            installer.found.as_ref(),
            &installer.wishes,
            &AtomicBool::new(false),
            &|_, _| {},
        ) {
            Ok(note) => {
                if let Some(note) = note {
                    eprintln!("{note}");
                }
                ExitCode::from(if engine::is_there() { 0 } else { 3 })
            }
            Err(trouble) => failed(&trouble),
        };
    }
    if PAYLOAD.is_empty() {
        installer.step = Step::Failed(Trouble::Damaged);
    }
    let Ok(window) = Window::new(&format!("dash {VERSION} setup"), None) else {
        return ExitCode::from(1);
    };
    window.show(installer.view());
    window.open(true);
    if after_dash && installer.found.is_some() && !PAYLOAD.is_empty() {
        installer.go_on(&window);
    }
    window.run(|window, event| installer.on(window, event));
    match installer.step {
        Step::Done(_) => ExitCode::SUCCESS,
        Step::EngineMissing | Step::GettingEngine(_) | Step::NoEngine(_) => ExitCode::from(3),
        Step::Failed(Trouble::Open) => ExitCode::from(2),
        _ => ExitCode::from(1),
    }
}

fn failed(trouble: &Trouble) -> ExitCode {
    let (title, text) = trouble.words(false);
    eprintln!("{title}. {text}");
    ExitCode::from(if *trouble == Trouble::Open { 2 } else { 1 })
}
