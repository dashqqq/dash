//! Firefox.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    Bookmark, Browser, Copies, Found, MOST_BOOKMARKS, MOST_TABS, OpenTab, Source, Visited, bytes,
    chromium::search_address, clean_title, is_web, lz4, part, visited,
};

const LIBRARY: &str = "places.sqlite";

pub fn detect(roaming: &Path) -> Vec<Source> {
    let home = roaming.join("Mozilla").join("Firefox");
    let list = bytes(&home.join("profiles.ini")).ok().flatten();
    let list = String::from_utf8_lossy(&list.unwrap_or_default()).into_owned();
    let mut found = Vec::new();
    for section in list.split("\n[").filter(|it| {
        it.trim_start_matches('[')
            .to_ascii_lowercase()
            .starts_with("profile")
    }) {
        let value = |key: &str| {
            section.lines().find_map(|line| {
                let (name, value) = line.split_once('=')?;
                (name.trim() == key).then(|| value.trim())
            })
        };
        let Some(path) = value("Path") else {
            continue;
        };
        let folder = if value("IsRelative") == Some("0") {
            PathBuf::from(path)
        } else {
            home.join(path)
        };
        // Not over the network, where looking alone would sign the user in.
        let is_far = path.starts_with(['\\', '/']);
        if !is_far && folder.join(LIBRARY).is_file() {
            found.push(Source {
                browser: Browser::Firefox,
                profile: clean_title(value("Name").unwrap_or("Default")),
                folder,
            });
        }
    }
    found
}

pub fn read(folder: &Path, copies: &Copies) -> Found {
    let file = folder.join(LIBRARY);
    // Bookmarks and history are in the same file, which is copied once.
    let library = if file.exists() {
        copies.database(&file).map(Some)
    } else {
        Ok(None)
    };
    let (bookmarks, history, older) = match &library {
        Ok(Some(library)) => {
            let (history, older) = match history(library) {
                Ok((pages, older)) => (Ok(pages), older),
                Err(error) => (part(Err(error)), 0),
            };
            (part(bookmarks(library)), history, older)
        }
        Ok(None) => (Ok(Vec::new()), Ok(Vec::new()), 0),
        Err(error) => {
            let trouble = crate::trouble(error);
            (Err(trouble), Err(trouble), 0)
        }
    };
    Found {
        bookmarks,
        history,
        older,
        engine: part(engine(folder)),
        tabs: part(tabs(folder)),
    }
}

fn seconds(time: i64) -> i64 {
    (time / 1_000_000).max(0)
}

fn history(library: &Connection) -> Result<(Vec<Visited>, usize)> {
    // Without frames, pictures inside pages and downloads.
    visited(
        library,
        "SELECT moz_places.url, moz_places.title, moz_historyvisits.visit_date
         FROM moz_historyvisits JOIN moz_places
           ON moz_places.id = moz_historyvisits.place_id
         WHERE moz_places.hidden = 0 AND moz_historyvisits.visit_type NOT IN (4, 7, 8)
         ORDER BY moz_places.last_visit_date DESC, moz_places.id,
           moz_historyvisits.visit_date DESC",
        seconds,
    )
}

struct Item {
    id: i64,
    title: String,
    url: Option<String>,
    added: i64,
    is_folder: bool,
}

fn bookmarks(library: &Connection) -> Result<Vec<Bookmark>> {
    let mut inside: HashMap<i64, Vec<Item>> = HashMap::new();
    let mut query = library.prepare(
        "SELECT moz_bookmarks.id, moz_bookmarks.parent, moz_bookmarks.type,
           moz_bookmarks.title, moz_bookmarks.dateAdded, moz_places.url,
           moz_bookmarks.guid
         FROM moz_bookmarks LEFT JOIN moz_places ON moz_places.id = moz_bookmarks.fk
         ORDER BY moz_bookmarks.parent, moz_bookmarks.position",
    )?;
    let mut rows = query.query([])?;
    let mut top = None;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        let (id, parent, kind): (i64, i64, i64) = (row.get(0)?, row.get(1)?, row.get(2)?);
        let guid: Option<String> = row.get(6)?;
        let title = match guid.as_deref() {
            Some("root________") => {
                top = Some(id);
                continue;
            }
            // Labels are a list of their own, of bookmarks that are also somewhere else.
            Some("tags________") => continue,
            Some("menu________") => "Bookmarks menu".into(),
            Some("toolbar_____") => "Bookmarks toolbar".into(),
            Some("unfiled_____") => "Other bookmarks".into(),
            Some("mobile______") => "Mobile bookmarks".into(),
            _ => row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        };
        let url: Option<String> = row.get(5)?;
        let is_folder = kind == 2;
        let is_page = kind == 1 && url.as_deref().is_some_and(is_web);
        count += 1;
        if (is_folder || is_page) && count <= MOST_BOOKMARKS {
            inside.entry(parent).or_default().push(Item {
                id,
                title: clean_title(&title),
                url: url.filter(|_| is_page),
                added: seconds(row.get::<_, Option<i64>>(4)?.unwrap_or_default()),
                is_folder,
            });
        }
    }
    let mut found = Vec::new();
    if let Some(top) = top {
        add(top, None, &mut inside, &mut found);
    }
    Ok(found)
}

/// Adds what is in a folder. Each is taken out of the list, so a folder that is inside
/// itself ends too.
fn add(
    id: i64,
    folder: Option<usize>,
    inside: &mut HashMap<i64, Vec<Item>>,
    found: &mut Vec<Bookmark>,
) {
    // Folders that still have to be gone through, each with its place in the list.
    let mut open = vec![(folder, inside.remove(&id).unwrap_or_default().into_iter())];
    while let Some((folder, items)) = open.last_mut() {
        let folder = *folder;
        let Some(item) = items.next() else {
            open.pop();
            // A folder that had nothing for dash in it.
            if folder.is_some_and(|at| found.len() == at + 1) {
                found.pop();
            }
            continue;
        };
        let at = found.len();
        found.push(Bookmark {
            title: item.title,
            url: item.url,
            added: item.added,
            folder,
        });
        if item.is_folder {
            let items = inside.remove(&item.id).unwrap_or_default();
            open.push((Some(at), items.into_iter()));
        }
    }
}

fn unpacked(path: &Path) -> Result<Option<Value>> {
    let Some(bytes) = bytes(path)? else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_slice(&lz4::unpack(&bytes)?)?))
}

fn engine(folder: &Path) -> Result<Option<String>> {
    let Some(file) = unpacked(&folder.join("search.json.mozlz4"))? else {
        return Ok(None);
    };
    let about = &file["metaData"];
    let name = ["defaultEngineId", "current"]
        .iter()
        .filter_map(|key| about[key].as_str())
        .find(|name| !name.is_empty());
    let Some(name) = name else {
        return Ok(None);
    };
    let engines = file["engines"].as_array().map_or(&[][..], Vec::as_slice);
    let engine = engines
        .iter()
        .find(|it| it["id"] == name || it["_name"] == name);
    let own = engine
        .and_then(|engine| engine["_urls"].as_array())
        .into_iter()
        .flatten()
        .find(|it| it["type"].as_str().is_none_or(|kind| kind == "text/html"));
    if let Some(own) = own {
        let mut url = own["template"].as_str().unwrap_or_default().to_owned();
        for it in own["params"].as_array().into_iter().flatten() {
            if let (Some(name), Some(value)) = (it["name"].as_str(), it["value"].as_str()) {
                url.push(if url.contains('?') { '&' } else { '?' });
                url.push_str(&format!("{name}={value}"));
            }
        }
        return Ok(search_address(&url));
    }
    // Those that come with it are only named.
    let name = name.to_ascii_lowercase();
    let known = [
        ("google", "https://www.google.com/search?q=%s"),
        ("bing", "https://www.bing.com/search?q=%s"),
        ("ddg", "https://duckduckgo.com/?q=%s"),
        ("duckduckgo", "https://duckduckgo.com/?q=%s"),
        ("ecosia", "https://www.ecosia.org/search?q=%s"),
        ("qwant", "https://www.qwant.com/?q=%s"),
    ];
    let known = known.iter().find(|(start, _)| name.starts_with(start));
    Ok(known.map(|(_, url)| (*url).to_owned()))
}

fn tabs(folder: &Path) -> Result<Vec<OpenTab>> {
    // The first is only there while Firefox runs, or after it crashed.
    for name in [
        "sessionstore-backups/recovery.jsonlz4",
        "sessionstore.jsonlz4",
    ] {
        let Some(file) = unpacked(&folder.join(name))? else {
            continue;
        };
        let windows = file["windows"].as_array().into_iter().flatten();
        let tabs = windows
            .flat_map(|window| window["tabs"].as_array().into_iter().flatten())
            .filter_map(|tab| {
                let pages = tab["entries"].as_array()?;
                let at = tab["index"].as_u64().unwrap_or_default() as usize;
                let page = pages.get(at.wrapping_sub(1)).or(pages.last())?;
                let url = page["url"].as_str().filter(|url| is_web(url))?;
                Some(OpenTab {
                    url: url.to_owned(),
                    title: clean_title(page["title"].as_str().unwrap_or_default()),
                    pinned: tab["pinned"].as_bool().unwrap_or_default(),
                })
            });
        return Ok(tabs.take(MOST_TABS).collect());
    }
    Ok(Vec::new())
}
