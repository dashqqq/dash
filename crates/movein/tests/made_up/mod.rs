//! Profiles of other browsers that never existed, for tests. No test may look at the real
//! ones on the PC that it runs on.

use std::{fs, path::Path};

use rusqlite::Connection;
use serde_json::json;

/// 1 January 2024, in seconds since 1970.
pub const THEN: i64 = 1_704_067_200;
const TO_1970: i64 = 11_644_473_600;

fn chromium_time(seconds: i64) -> i64 {
    (seconds + TO_1970) * 1_000_000
}

fn numbers(list: &[i32]) -> Vec<u8> {
    list.iter().flat_map(|it| it.to_le_bytes()).collect()
}

fn command(file: &mut Vec<u8>, kind: u8, content: &[u8]) {
    file.extend((content.len() as u16 + 1).to_le_bytes());
    file.push(kind);
    file.extend(content);
}

fn tab(file: &mut Vec<u8>, tab: i32, url: &str, title: &str) {
    command(file, 0, &numbers(&[1, tab]));
    command(file, 2, &numbers(&[tab, tab]));
    let mut content = numbers(&[tab, 0, url.len() as i32]);
    content.extend(url.bytes());
    content.resize(content.len().next_multiple_of(4), 0);
    let title: Vec<u16> = title.encode_utf16().collect();
    content.extend((title.len() as i32).to_le_bytes());
    content.extend(title.iter().flat_map(|it| it.to_le_bytes()));
    content.resize(content.len().next_multiple_of(4), 0);
    let mut whole = numbers(&[content.len() as i32]);
    whole.extend(content);
    command(file, 6, &whole);
    command(file, 7, &numbers(&[tab, 0]));
}

/// The database of its history, still open, as while that browser runs.
pub fn chromium_history(folder: &Path, pages: usize) -> Connection {
    let mut database = Connection::open(folder.join("History")).unwrap();
    database
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE urls (id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR,
                 visit_count INTEGER, typed_count INTEGER, last_visit_time INTEGER,
                 hidden INTEGER);
             CREATE TABLE visits (id INTEGER PRIMARY KEY, url INTEGER, visit_time INTEGER,
                 from_visit INTEGER, transition INTEGER);",
        )
        .unwrap();
    let change = database.transaction().unwrap();
    for number in 1..=pages as i64 {
        let time = chromium_time(THEN + number * 60);
        change
            .execute(
                "INSERT INTO urls VALUES (?1, ?2, ?3, 2, 0, ?4, 0)",
                (
                    number,
                    format!("https://old{}.example/page/{number}", number % 50),
                    format!("Old page {number}"),
                    time,
                ),
            )
            .unwrap();
        // Two visits, and one in a frame, which does not count.
        for (before, transition) in [(0, 0x3000_0000_i64), (30, 1), (40, 3)] {
            change
                .execute(
                    "INSERT INTO visits (url, visit_time, from_visit, transition)
                     VALUES (?, ?, 0, ?)",
                    (number, time - before * 1_000_000, transition),
                )
                .unwrap();
        }
    }
    change
        .execute_batch(
            "INSERT INTO urls VALUES (900001, 'chrome://settings/', 'Settings', 1, 0, 1, 0);
             INSERT INTO visits (url, visit_time, transition) VALUES (900001, 1, 0);
             INSERT INTO urls VALUES (900002, 'https://hidden.example/', 'Hidden', 1, 0, 1, 1);
             INSERT INTO visits (url, visit_time, transition) VALUES (900002, 1, 0);",
        )
        .unwrap();
    change.commit().unwrap();
    database
}

/// The folder "User Data" of a browser that is built on Chromium, with two profiles.
pub fn chromium(user_data: &Path, pages: usize) -> Connection {
    let first = user_data.join("Default");
    let second = user_data.join("Profile 1");
    for folder in [&first, &second] {
        fs::create_dir_all(folder.join("Sessions")).unwrap();
    }
    let state = json!({ "profile": { "info_cache": {
        "Default": { "name": "Home" },
        "Profile 1": { "name": "Work" },
        "Gone": { "name": "Deleted" },
        "..\\..\\Outside": { "name": "Evil" },
    } } });
    fs::write(user_data.join("Local State"), state.to_string()).unwrap();
    let link = |name: &str, url: &str| {
        json!({ "type": "url", "name": name, "url": url,
            "date_added": chromium_time(THEN).to_string() })
    };
    let folder = |name: &str, children: serde_json::Value| {
        json!({ "type": "folder", "name": name, "children": children,
            "date_added": chromium_time(THEN).to_string() })
    };
    let marks = json!({ "checksum": "", "version": 1, "roots": {
        "bookmark_bar": folder("Bookmarks bar", json!([
            link("First", "https://first.example/"),
            folder("Recipes", json!([
                link("Soup & bread", "https://soup.example/?a=1&b=2"),
                folder("Empty", json!([])),
            ])),
            link("Script", "javascript:alert(1)"),
        ])),
        "other": folder("Other bookmarks", json!([
            link("Third", "http://third.example/"),
        ])),
        "synced": folder("Mobile bookmarks", json!([])),
    } });
    fs::write(first.join("Bookmarks"), marks.to_string()).unwrap();
    fs::write(second.join("Bookmarks"), marks.to_string()).unwrap();
    let preferences = json!({ "default_search_provider_data": { "template_url_data": {
        "url": "https://www.startpage.com/sp/search?query={searchTerms}&{google:RLZ}pg=0",
    } } });
    fs::write(first.join("Preferences"), preferences.to_string()).unwrap();
    // What dash must never look at.
    fs::write(first.join("Login Data"), "SECRET-PASSWORDS").unwrap();
    let mut session = b"SNSS\x03\0\0\0".to_vec();
    tab(&mut session, 1, "https://open.example/one", "One");
    tab(&mut session, 2, "https://open.example/two", "Two");
    tab(&mut session, 3, "chrome://newtab/", "New Tab");
    let sessions = first.join("Sessions");
    fs::write(sessions.join("Session_13300000000000001"), &session).unwrap();
    fs::write(
        sessions.join("Session_13300000000000002"),
        b"SNSS\x03\0\0\0",
    )
    .unwrap();
    fs::write(sessions.join("Tabs_13300000000000002"), b"SNSS\x03\0\0\0").unwrap();
    chromium_history(&first, pages)
}

fn packed(value: &serde_json::Value) -> Vec<u8> {
    let text = value.to_string();
    let mut out = b"mozLz40\0".to_vec();
    out.extend((text.len() as u32).to_le_bytes());
    assert!(text.len() >= 15);
    out.push(0xf0);
    let mut rest = text.len() - 15;
    while rest >= 255 {
        out.push(255);
        rest -= 255;
    }
    out.push(rest as u8);
    out.extend(text.bytes());
    out
}

/// The folder "Roaming" with a profile of Firefox in it.
pub fn firefox(roaming: &Path) -> Connection {
    let home = roaming.join("Mozilla").join("Firefox");
    let profile = home.join("Profiles").join("abc.default-release");
    fs::create_dir_all(profile.join("sessionstore-backups")).unwrap();
    fs::write(
        home.join("profiles.ini"),
        "[Install1]\nDefault=Profiles/abc.default-release\n\n\
         [Profile1]\nName=default\nIsRelative=1\nPath=Profiles/gone\n\n\
         [Profile0]\r\nName=default-release\r\nIsRelative=1\r\nPath=Profiles/abc.default-release\r\n\n\
         [Profile2]\nName=far\nIsRelative=0\nPath=\\\\server\\share\\profile\n",
    )
    .unwrap();
    let database = Connection::open(profile.join("places.sqlite")).unwrap();
    database
        .execute_batch(&format!(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url LONGVARCHAR,
                 title LONGVARCHAR, hidden INTEGER, last_visit_date INTEGER);
             CREATE TABLE moz_historyvisits (id INTEGER PRIMARY KEY, place_id INTEGER,
                 visit_date INTEGER, visit_type INTEGER);
             CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER,
                 parent INTEGER, position INTEGER, title LONGVARCHAR, dateAdded INTEGER,
                 guid TEXT);
             INSERT INTO moz_places VALUES
                 (1, 'https://fox.example/', 'Fox', 0, {now}),
                 (2, 'https://saved.example/', NULL, 0, NULL),
                 (3, 'place:sort=8', NULL, 0, NULL),
                 (4, 'https://frame.example/', 'Frame', 1, {now});
             INSERT INTO moz_historyvisits (place_id, visit_date, visit_type) VALUES
                 (1, {now}, 1), (1, {now} - 60000000, 2), (4, {now}, 4);
             INSERT INTO moz_bookmarks VALUES
                 (1, 2, NULL, 0, 0, '', {now}, 'root________'),
                 (2, 2, NULL, 1, 0, 'menu', {now}, 'menu________'),
                 (3, 2, NULL, 1, 1, 'toolbar', {now}, 'toolbar_____'),
                 (4, 2, NULL, 1, 2, 'tags', {now}, 'tags________'),
                 (5, 2, NULL, 4, 0, 'label', {now}, 'aaaaaaaaaaaa'),
                 (6, 1, 2, 5, 0, NULL, {now}, 'aaaaaaaaaaab'),
                 (7, 2, NULL, 3, 0, 'Folder', {now}, 'aaaaaaaaaaac'),
                 (8, 1, 2, 7, 0, 'Saved', {now}, 'aaaaaaaaaaad'),
                 (9, 1, 3, 3, 1, 'Most visited', {now}, 'aaaaaaaaaaae'),
                 (10, 2, NULL, 10, 0, 'Inside itself', {now}, 'aaaaaaaaaaaf');",
            now = THEN * 1_000_000
        ))
        .unwrap();
    let search = json!({ "version": 1, "metaData": { "defaultEngineId": "ddg@search.mozilla.org" },
        "engines": [{ "id": "ddg@search.mozilla.org", "_name": "DuckDuckGo" }] });
    fs::write(profile.join("search.json.mozlz4"), packed(&search)).unwrap();
    let session = json!({ "windows": [{ "tabs": [
        { "index": 2, "pinned": true, "entries": [
            { "url": "https://fox.example/before", "title": "Before" },
            { "url": "https://fox.example/now", "title": "Now" },
        ] },
        { "index": 1, "entries": [{ "url": "about:config", "title": "Settings" }] },
    ] }] });
    let recovery = profile
        .join("sessionstore-backups")
        .join("recovery.jsonlz4");
    fs::write(recovery, packed(&session)).unwrap();
    database
}
