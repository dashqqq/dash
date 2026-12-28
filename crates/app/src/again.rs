//! Starting dash again, for a setting that the engine reads only once.

use std::{
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// The engine writes its profile before it ends. The next one would otherwise be given this one,
/// with the old options, or none at all.
const ENGINE_LIMIT: Duration = Duration::from_secs(15);

static WANTED: AtomicBool = AtomicBool::new(false);
/// The setup of a new version starts dash again.
static BY_SETUP: AtomicBool = AtomicBool::new(false);

/// The user has agreed. dash ends now, and then begins again.
pub fn wanted(by_setup: bool) {
    BY_SETUP.store(by_setup, Ordering::Relaxed);
    WANTED.store(true, Ordering::Relaxed);
}

/// Call last, when nothing holds the profile any more.
pub fn start_if_wanted(updates: Option<&crate::updates::Updates>) {
    if !WANTED.load(Ordering::Relaxed) {
        return;
    }
    if !engine::wait_for_end(ENGINE_LIMIT) {
        tracing::warn!("the engine did not end in time");
    }
    if BY_SETUP.load(Ordering::Relaxed) {
        let started = updates.map(crate::updates::Updates::start_setup);
        match started {
            Some(Ok(setup)) => {
                let _ = writeln!(std::io::stdout(), "dash 0 setup {setup}");
                return;
            }
            // Then this version begins again. Nothing has changed.
            Some(Err(error)) => tracing::error!(%error, "the update did not start"),
            None => {}
        }
    }
    let program = std::env::current_exe();
    let args = the_same(std::env::args().skip(1));
    let next = program
        .map_err(anyhow::Error::from)
        .and_then(|it| crate::child::start(&it, &args));
    let error = match next {
        Ok(next) => {
            // For the tests. Nobody else listens, and then it does not matter.
            let _ = writeln!(std::io::stdout(), "dash 0 again {}", next);
            return;
        }
        Err(error) => error,
    };
    crate::native::show_startup_error(&format!(
        "dash has closed, but could not start again.\n\n{error}\n\nStart it yourself. Your \
             tabs come back."
    ));
}

/// What dash was started with, without the addresses: those tabs are among the saved ones.
fn the_same(args: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut kept = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--tab" {
            args.next();
        } else if arg == "--updates-from" {
            // For tests. Its server looks like an address to open, and is none.
            kept.push(arg);
            kept.extend(args.by_ref().take(2));
        } else if !crate::options::is_web_address(&arg) {
            kept.push(arg);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_not_opened_twice() {
        let args = [
            "--profile",
            "D:\\p",
            "--tab",
            "https://a.example",
            "--updates-from",
            "http://127.0.0.1:1",
            "key",
            "--mute",
            "https://b.example",
        ];
        let kept = the_same(args.map(str::to_owned));
        let updates = ["--updates-from", "http://127.0.0.1:1", "key"];
        let wanted = [&["--profile", "D:\\p"], &updates[..], &["--mute"]].concat();
        assert_eq!(kept, wanted);
    }
}
