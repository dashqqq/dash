//! The second start of dash asks the running one to come to the front, or to open one address.
//!
//! It works like the way for an agent: a pipe with a new name each time, which only programs of
//! this Windows user can open, and a secret in the profile. The door takes one line and answers
//! with one. It passes the text on, and whoever keeps it must check what it says.

use std::{
    fs::File,
    io::BufReader,
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::{
    Session,
    pipe::{connect, create, line, open, say},
};

/// More than any address that dash opens.
const LONGEST: u64 = 1 << 16;
/// So many can stand at the door. One that says nothing does not keep the others out.
const AT_ONCE: u32 = 8;
const ANSWER: Duration = Duration::from_secs(10);

/// Somebody wants the window, and perhaps an address in it.
pub struct Knock {
    pub address: Option<String>,
    /// Whether it was done. Without an answer the other one starts by itself, if it can.
    pub done: mpsc::Sender<bool>,
}

/// Take it down with `end`.
pub fn keep_door(folder: &Path, tell: impl Fn(Knock) + Send + Clone + 'static) -> Result<Session> {
    let session = Session::door(folder)?;
    let mut next = create(&session.pipe, AT_ONCE, true)?;
    session.publish()?;
    let ours = session.clone();
    std::thread::Builder::new()
        .name("door".into())
        .spawn(move || {
            loop {
                if let Err(error) = connect(&next) {
                    tracing::warn!(%error, "the door is shut");
                    return;
                }
                // With all places taken it tries again until one is free.
                let another = loop {
                    match create(&ours.pipe, AT_ONCE, false) {
                        Ok(pipe) => break pipe,
                        Err(_) => std::thread::sleep(Duration::from_millis(200)),
                    }
                };
                let here = std::mem::replace(&mut next, another);
                let (ours, tell) = (ours.clone(), tell.clone());
                let spoken = std::thread::Builder::new().spawn(move || {
                    if let Err(error) = answer(&here, &ours, &tell) {
                        tracing::info!(%error, "nothing at the door");
                    }
                });
                if spoken.is_err() {
                    tracing::warn!("no thread for the door");
                }
            }
        })
        .context("no thread for the door")?;
    Ok(session)
}

fn answer(pipe: &File, session: &Session, tell: &impl Fn(Knock)) -> Result<()> {
    let said = line(&mut BufReader::new(pipe), LONGEST)?;
    let secret = said.get("secret").and_then(Value::as_str);
    ensure!(
        secret.is_some_and(|secret| session.is_right(secret)),
        "a wrong secret"
    );
    let address = match said.get("open") {
        None | Some(Value::Null) => None,
        Some(address) => Some(address.as_str().context("not an address")?.to_owned()),
    };
    let (done, answer) = mpsc::channel();
    tell(Knock { address, done });
    let ok = answer.recv_timeout(ANSWER).unwrap_or(false);
    say(pipe, &json!({ "ok": ok }))
}

/// The next place is free a moment after somebody has taken the last one.
fn reach(session: &Session) -> Result<File> {
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        match open(session) {
            Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            result => return result,
        }
    }
}

/// Asks the dash that has this profile open. An error means that none answers.
pub fn knock(folder: &Path, address: Option<&str>) -> Result<()> {
    let session = Session::find_door(folder)?;
    let pipe = reach(&session)?;
    // The user has started this one, so Windows lets it say who may come to the front.
    // SAFETY: It takes the number of a process. If Windows says no, the taskbar button flashes.
    let _ = unsafe { AllowSetForegroundWindow(session.process) };
    say(&pipe, &json!({ "secret": session.secret, "open": address }))?;
    let answer = line(&mut BufReader::new(&pipe), LONGEST)?;
    ensure!(answer["ok"] == true, "it did not do it");
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    #[test]
    fn only_with_the_secret_and_only_one_text() {
        let folder = std::env::temp_dir().join(format!("dash-door-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(knock(&folder, None).is_err());
        let (sender, heard) = mpsc::channel();
        let door = keep_door(&folder, move |knock| {
            let _ = knock.done.send(knock.address.as_deref() != Some("no"));
            let _ = sender.send(knock.address);
        })
        .unwrap();

        // Somebody who only stands there.
        let silent = reach(&door).unwrap();
        for wrong in [
            "{\"open\":\"https://a.example\"}\n".to_owned(),
            "{\"secret\":\"\",\"open\":null}\n".into(),
            "nonsense\n".into(),
            format!("{{\"secret\":\"{}\",\"open\":[\"x\"]}}\n", door.secret),
            format!(
                "{{\"secret\":\"{}\",\"open\":\"{}\"}}\n",
                door.secret,
                "x".repeat(1 << 17)
            ),
        ] {
            let mut pipe = reach(&door).unwrap();
            let _ = pipe.write_all(wrong.as_bytes());
            let mut answer = Vec::new();
            let _ = pipe.read_to_end(&mut answer);
            assert!(answer.is_empty());
        }
        assert!(heard.try_recv().is_err());

        knock(&folder, None).unwrap();
        knock(&folder, Some("https://a.example/ä")).unwrap();
        assert!(knock(&folder, Some("no")).is_err());
        let all: Vec<_> = heard.try_iter().map(Option::unwrap_or_default).collect();
        assert_eq!(all, ["", "https://a.example/ä", "no"]);
        drop(silent);
        door.end();
        assert!(knock(&folder, None).is_err());
        std::fs::remove_dir(&folder).unwrap();
    }
}
