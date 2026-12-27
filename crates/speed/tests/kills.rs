//! Stops a downloading program by force, again and again, and goes on in a new one.

mod common;

use std::{
    process::{Command, Stdio},
    sync::{Arc, mpsc},
    time::Duration,
};

use common::{Habits, Site, content};
use speed::{Disk, Ending, Order, Protocol, start};

const SIZE: u64 = (40 << 20) + 5;

/// The program that is stopped. Without its variables it does nothing.
#[test]
fn child() {
    let (Ok(url), Ok(folder)) = (std::env::var("SPEED_URL"), std::env::var("SPEED_FOLDER")) else {
        return;
    };
    let folder = std::path::Path::new(&folder);
    let (disk, known) = Disk::open(&folder.join("file"), &folder.join("notes")).unwrap();
    let there = known.as_ref().map_or(0, |known| known.pieces().len());
    println!("begins with {there} pieces");
    let (sender, ending) = mpsc::channel();
    let order = Order {
        url,
        agent: "dash test".into(),
        private: false,
        referrer: String::new(),
        cookies: Arc::new(|_| String::new()),
        store: Some(Arc::new(disk)),
        known,
        size: None,
        page: false,
        connections: Some(4),
        most: 8,
        line: None,
        wifi: false,
        best: Protocol::Two,
    };
    let _job = start(order, move |ending| sender.send(ending).unwrap());
    assert_eq!(ending.recv().unwrap(), Ending::Whole);
}

#[test]
fn stopped_by_force_it_goes_on() {
    let site = Site::start(Habits {
        size: SIZE,
        each: Some(3 << 20),
        ..Habits::default()
    });
    let folder = std::env::temp_dir().join(format!("dash-speed-kills-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut stops = 0;
    let whole = loop {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["child", "--exact"])
            .env("SPEED_URL", site.url())
            .env("SPEED_FOLDER", &folder)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        // Only this very process, through its handle.
        std::thread::sleep(Duration::from_millis(300 + stops * 397 % 3100));
        if let Some(status) = child.try_wait().unwrap() {
            break status.success();
        }
        child.kill().unwrap();
        child.wait().unwrap();
        stops += 1;
        assert!(stops < 60, "it never gets further");
    };
    let bytes = std::fs::read(folder.join("file")).unwrap();
    let sent = site.sent.load(std::sync::atomic::Ordering::SeqCst);
    println!(
        "{stops} stops, {:.2} times the file was sent",
        sent as f64 / SIZE as f64
    );
    assert!(whole && bytes == content(1, 0, SIZE as usize));
    std::fs::remove_dir_all(&folder).unwrap();
}
