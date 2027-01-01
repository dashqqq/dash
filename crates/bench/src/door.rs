//! `bench door`: starting dash while it is open, as from the taskbar or by a link in another
//! program, and everything that somebody else could try to send that way.

use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SW_MINIMIZE, ShowWindow};

use crate::{
    Profile,
    choices::Test,
    hand::Hand,
    leave::{Checks, print},
};

/// More than dash needs, and less than it waits for one that does not answer.
pub const LIMIT: Duration = Duration::from_secs(10);

fn program() -> Result<PathBuf> {
    Ok(match std::env::var_os("DASH_TEST_PROGRAM") {
        Some(program) => program.into(),
        None => std::env::current_exe()?.with_file_name("dash.exe"),
    })
}

/// What becomes of another start with these words. A message to the user would keep it open.
pub fn start(profile: &Path, more: &[&str], limit: Duration) -> Result<String> {
    let place = std::env::var("DASH_TEST_PLACE").ok();
    let mut dash = crate::guard::start(
        Command::new(program()?)
            .arg("--profile")
            .arg(profile)
            .args(
                place
                    .iter()
                    .flat_map(|place| ["--at", place])
                    .filter(|_| more.is_empty()),
            )
            .args(more)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    )?;
    let end = Instant::now() + limit;
    while Instant::now() < end {
        if let Some(status) = dash.try_wait()? {
            return Ok(if status.success() { "done" } else { "refused" }.into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    // The handle can only be the one that was started here.
    dash.kill()?;
    dash.wait()?;
    Ok("still open".into())
}

/// Sends this to the door as it is. Whether anything came back.
fn whisper(pipe: &str, said: &[u8]) -> Result<bool> {
    let end = Instant::now() + Duration::from_secs(5);
    let mut pipe = loop {
        match File::options().read(true).write(true).open(pipe) {
            Ok(pipe) => break pipe,
            Err(error) if Instant::now() > end => return Err(error.into()),
            Err(_) => thread::sleep(Duration::from_millis(20)),
        }
    };
    let _ = pipe.write_all(said);
    let mut answer = Vec::new();
    let _ = pipe.read_to_end(&mut answer);
    Ok(answer.windows(4).any(|it| it == b"true"))
}

pub fn run(port: u16) -> Result<()> {
    let mut checks = Checks::new();
    let home = Profile::new()?;
    let mut test = Test::start(port, &home.0, &["article"])?;
    let data = home.0.join("data");
    let hand = Hand::new(test.dash.running.id())?;
    let main = hand.main()?;

    // SAFETY: A window of the dash that this test has started.
    let _ = unsafe { ShowWindow(main, SW_MINIMIZE) };
    thread::sleep(Duration::from_millis(500));
    let time = Instant::now();
    checks.push((
        "another start ends without a message",
        start(&data, &[], LIMIT)?,
        "done",
    ));
    println!("     after {:.1} s", time.elapsed().as_secs_f32());
    thread::sleep(Duration::from_millis(500));
    // SAFETY: It only asks.
    let small = unsafe { IsIconic(main) }.as_bool().to_string();
    checks.push(("the window is there again", small, "false"));
    checks.push(("and has no new tab", test.is("tab ")?, "tab 1 of 1"));

    let story = format!("http://127.0.0.1:{port}/story");
    checks.push(("a link", start(&data, &[&story], LIMIT)?, "done"));
    test.wait("loaded 2 true")?;
    checks.push(("is in a new tab", test.is("tab ")?, "tab 2 of 2"));
    let right = test.is("at ")?.ends_with(&story).to_string();
    checks.push(("the right one", right, "true"));

    // What a page or a document can make another program start dash with.
    let after = format!("{story}\" --control");
    let cases: [&[&str]; 14] = [
        &["file:///C:/Windows/win.ini"],
        &["C:\\Windows\\win.ini"],
        &["\\\\server\\share\\x.html"],
        &["javascript:alert(1)"],
        &["data:text/html,x"],
        &["edge://settings"],
        &["view-source:http://127.0.0.1/"],
        &["ms-settings:"],
        &["http:///x"],
        &[&after],
        &[&story, "--downloads", "C:/"],
        &[&story, "--control"],
        &["--downloads", "C:/", &story],
        &[&story, &story],
    ];
    // Each of them shows the user a message, which nobody here closes.
    let mut wrong = 0;
    for case in cases {
        let seen = start(&data, case, Duration::from_millis(1500))?;
        if seen == "done" {
            println!("     {case:?}: {seen}");
            wrong += 1;
        }
    }
    checks.push(("odd starts that were taken", wrong.to_string(), "0"));

    // Another program of this user, which reads the profile and talks to the pipe itself.
    let session = std::fs::read(data.join("door.json")).context("there is no door");
    let session: serde_json::Value = match &session {
        Ok(session) => serde_json::from_slice(session)?,
        Err(_) => serde_json::Value::Null,
    };
    let pipe = session["pipe"].as_str().unwrap_or_default();
    let secret = session["secret"].as_str().unwrap_or_default();
    if pipe.is_empty() {
        checks.push(("there is a door", "false".into(), "true"));
        test.end(&home.0)?;
        return print(checks);
    }
    let with = |rest: &str| format!("{{\"secret\":\"{secret}\",{rest}}}\n").into_bytes();
    let mut taken = Vec::new();
    for (name, said) in [
        ("no secret", b"{\"open\":\"http://127.0.0.1/\"}\n".to_vec()),
        (
            "a wrong secret",
            format!("{{\"secret\":\"{}\",\"open\":null}}\n", "0".repeat(64)).into_bytes(),
        ),
        ("nonsense", b"\xff\xfe\0\0 what\n".to_vec()),
        ("nothing", b"\n".to_vec()),
        ("a list", with("\"open\":[\"http://127.0.0.1/\"]")),
        ("a file", with("\"open\":\"file:///C:/Windows/win.ini\"")),
        ("a script", with("\"open\":\"javascript:alert(1)\"")),
        ("the engine", with("\"open\":\"edge://settings\"")),
        ("a zero", with("\"open\":\"http://127.0.0.1/\\u0000x\"")),
        ("a new line", with("\"open\":\"http://127.0.0.1/\\nx\"")),
        ("nothing to open", with("\"open\":\"\"")),
        (
            "too long",
            with(&format!(
                "\"open\":\"http://127.0.0.1/{}\"",
                "x".repeat(40_000)
            )),
        ),
        ("far too long", vec![b'x'; 1 << 20]),
    ] {
        if whisper(pipe, &said)? {
            taken.push(name);
        }
    }
    checks.push(("what the door took", format!("{taken:?}"), "[]"));
    // Commands of the tests are not known here.
    whisper(
        pipe,
        &with("\"open\":null,\"control\":\"quit\",\"command\":\"quit\""),
    )?;
    checks.push(("tabs after all that", test.is("tab ")?, "tab 2 of 2"));

    // Some who only stand there.
    let silent: Vec<_> = (0..5)
        .filter_map(|_| {
            thread::sleep(Duration::from_millis(100));
            File::options().read(true).write(true).open(pipe).ok()
        })
        .collect();
    let there = start(&data, &[&story], LIMIT)?;
    checks.push(("a link while others stand at the door", there, "done"));
    checks.push(("they were there", silent.len().to_string(), "5"));
    drop(silent);
    test.log.quiet(&test.dash, 500);
    checks.push(("one more tab", test.is("tab ")?, "tab 3 of 3"));

    test.end(&home.0)?;
    checks.push((
        "the door goes with the window",
        data.join("door.json").exists().to_string(),
        "false",
    ));
    print(checks)
}
