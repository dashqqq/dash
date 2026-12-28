//! Removes dash from the current Windows account, with a window, or without one (`--silent`).

#![windows_subsystem = "windows"]

use std::process::ExitCode;

use setup::{
    Trouble, only_one,
    remover::{Remover, Step, hand_over, take_away},
    window::Window,
};

const HELP: &str = "dash-uninstall [--silent [--delete-data]]
Ends with 0: removed, 1: failed, 2: dash is open.";

fn main() -> ExitCode {
    setup::load_only_from_windows();
    let words: Vec<_> = std::env::args().skip(1).collect();
    if words
        .iter()
        .any(|it| !["--silent", "/S", "--delete-data"].contains(&it.as_str()))
    {
        eprintln!("{HELP}");
        return ExitCode::from(1);
    }
    let silent = words.iter().any(|it| it != "--delete-data");
    match hand_over(&words) {
        Ok(true) => return ExitCode::SUCCESS,
        Ok(false) => {}
        Err(error) => return failed(&Trouble::Other(error.to_string())),
    }
    let Some(_one) = only_one() else {
        return failed(&Trouble::Other(
            "dash is being installed or removed already.".into(),
        ));
    };
    setup::tidy();
    let mut remover = match Remover::new() {
        Ok(remover) => remover,
        Err(trouble) => return failed(&trouble),
    };
    // In a window, the user decides that there.
    if silent {
        if !words.iter().any(|it| it == "--delete-data") {
            remover.data.clear();
        }
        return match take_away(&remover.folder, &remover.data, &|_| {}) {
            Ok(()) => ExitCode::SUCCESS,
            Err(trouble) => failed(&trouble),
        };
    }
    let Ok(window) = Window::new("Remove dash", None) else {
        return ExitCode::from(1);
    };
    window.show(remover.view());
    window.open(true);
    window.run(|window, event| remover.on(window, event));
    match remover.step {
        Step::Done => ExitCode::SUCCESS,
        Step::Failed(Trouble::Open) => ExitCode::from(2),
        _ => ExitCode::from(1),
    }
}

fn failed(trouble: &Trouble) -> ExitCode {
    let (title, text) = trouble.words(false);
    eprintln!("{title}. {text}");
    ExitCode::from(if *trouble == Trouble::Open { 2 } else { 1 })
}
