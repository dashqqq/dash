//! Chrome, Edge, Brave, Opera and Vivaldi. They keep the same files.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::Result;
use serde_json::Value;

use crate::{
    Bookmark, Browser, Copies, Found, MOST_BOOKMARKS, OpenTab, Places, Source, Visited, bytes,
    clean_title, is_web, json, part, snss, visited,
};

/// Seconds between 1601 and 1970.
const TO_1970: i64 = 11_644_473_600;

pub fn detect(places: &Places) -> Vec<Source> {
    let local = |path: &str| places.local.join(path).join("User Data");
    let opera = |name: &str| places.roaming.join("Opera Software").join(name);
    [
        (Browser::Chrome, local("Google/Chrome")),
        (Browser::Edge, local("Microsoft/Edge")),
        (Browser::Brave, local("BraveSoftware/Brave-Browser")),
        (Browser::Opera, opera("Opera Stable")),
        (Browser::Opera, opera("Opera GX Stable")),
        (Browser::Vivaldi, local("Vivaldi")),
    ]
    .into_iter()
    .flat_map(|(browser, folder)| profiles(browser, &folder))
    .collect()
}

fn profiles(browser: Browser, folder: &Path) -> Vec<Source> {
    let has_something = |folder: &PathBuf| {
        ["History", "Bookmarks"]
            .iter()
            .any(|name| folder.join(name).is_file())
    };
    let state = json(&folder.join("Local State")).ok().flatten();
    let names = state
        .as_ref()
        .and_then(|state| state["profile"]["info_cache"].as_object());
    let mut found: Vec<Source> = names
        .into_iter()
        .flatten()
        // A name of a folder, and never a way out of it.
        .filter(|(place, _)| is_plain(place))
        .map(|(place, about)| Source {
            browser,
            profile: clean_title(about["name"].as_str().unwrap_or(place)),
            folder: folder.join(place),
        })
        .filter(|it| has_something(&it.folder))
        .collect();
    if found.is_empty() {
        // Opera had its only profile in the folder itself for a long time.
        let places = [folder.join("Default"), folder.to_owned()];
        found.extend(places.into_iter().find(has_something).map(|folder| Source {
            browser,
            profile: "Default".into(),
            folder,
        }));
    }
    found
}

fn is_plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.contains("..")
        && !name.contains(['/', '\\', ':'])
}

pub fn read(browser: Browser, folder: &Path, copies: &Copies) -> Found {
    let (history, older) = match history(folder, copies) {
        Ok((pages, older)) => (Ok(pages), older),
        Err(error) => (part(Err(error)), 0),
    };
    Found {
        bookmarks: part(bookmarks(folder)),
        history,
        older,
        engine: part(engine(browser, folder)),
        tabs: part(tabs(folder)),
    }
}

fn seconds(time: i64) -> i64 {
    (time / 1_000_000 - TO_1970).max(0)
}

fn bookmarks(folder: &Path) -> Result<Vec<Bookmark>> {
    let mut found = Vec::new();
    let Some(file) = json(&folder.join("Bookmarks"))? else {
        return Ok(found);
    };
    let Some(roots) = file["roots"].as_object() else {
        return Ok(found);
    };
    for (name, root) in roots {
        match name.as_str() {
            "trash" => {}
            // Opera keeps more of them one step deeper.
            "custom_root" => {
                for (name, root) in root.as_object().into_iter().flatten() {
                    if name != "trash" {
                        add(root, None, &mut found);
                    }
                }
            }
            _ => add(root, None, &mut found),
        }
    }
    Ok(found)
}

/// Adds a bookmark, or a folder with all that is in it. The reader of the file already
/// limits how deep they can be.
fn add(node: &Value, folder: Option<usize>, found: &mut Vec<Bookmark>) {
    if found.len() >= MOST_BOOKMARKS {
        return;
    }
    let title = clean_title(node["name"].as_str().unwrap_or_default());
    let added = match &node["date_added"] {
        Value::String(text) => text.parse().ok(),
        number => number.as_i64(),
    };
    let added = seconds(added.unwrap_or_default());
    if let Some(url) = node["url"].as_str() {
        if is_web(url) {
            found.push(Bookmark {
                title,
                url: Some(url.to_owned()),
                added,
                folder,
            });
        }
        return;
    }
    let children = node["children"].as_array().map_or(&[][..], Vec::as_slice);
    if children.is_empty() {
        return;
    }
    let at = found.len();
    found.push(Bookmark {
        title,
        url: None,
        added,
        folder,
    });
    for child in children {
        add(child, Some(at), found);
    }
    // A folder that had nothing for dash in it.
    if found.len() == at + 1 {
        found.pop();
    }
}

fn history(folder: &Path, copies: &Copies) -> Result<(Vec<Visited>, usize)> {
    let file = folder.join("History");
    if !file.exists() {
        return Ok((Vec::new(), 0));
    }
    let database = copies.database(&file)?;
    // Without what only a frame inside a page opened, and what the browser hides itself.
    visited(
        &database,
        "SELECT urls.url, urls.title, visits.visit_time
         FROM visits JOIN urls ON urls.id = visits.url
         WHERE urls.hidden = 0 AND (visits.transition & 255) NOT IN (3, 4)
         ORDER BY urls.last_visit_time DESC, urls.id, visits.visit_time DESC",
        seconds,
    )
}

fn engine(browser: Browser, folder: &Path) -> Result<Option<String>> {
    for name in ["Preferences", "Secure Preferences"] {
        let Some(file) = json(&folder.join(name))? else {
            continue;
        };
        let data = &file["default_search_provider_data"]["template_url_data"];
        if let Some(url) = data["url"].as_str() {
            return Ok(search_address(url));
        }
    }
    // The file only names an engine that is not the one it came with.
    Ok(match browser {
        Browser::Chrome => Some("https://www.google.com/search?q=%s".into()),
        Browser::Edge => Some("https://www.bing.com/search?q=%s".into()),
        _ => None,
    })
}

/// The address with `%s` for the words, without anything that only that browser knows.
pub fn search_address(template: &str) -> Option<String> {
    let url = template
        .replace("{google:baseURL}", "https://www.google.com/")
        .replace("{bing:baseURL}", "https://www.bing.com/")
        .replace("{inputEncoding}", "UTF-8")
        .replace("{searchTerms}", "%s");
    let (page, query) = url.split_once('?').unwrap_or((&url, ""));
    let host = page.split('/').nth(2).unwrap_or_default();
    // These two add who sent the user, which is nobody's business.
    let only_words = host.starts_with("www.google.") || host == "www.bing.com";
    let query: Vec<&str> = query
        .split('&')
        // What belongs to the browser can stand right before a part of the address.
        .map(|it| it.rsplit_once('}').map_or(it, |(_, rest)| rest))
        .filter(|it| !it.is_empty() && !it.contains('{'))
        .filter(|it| !it.ends_with('=') && (!only_words || it.contains("%s")))
        .collect();
    let url = if query.is_empty() {
        page.to_owned()
    } else {
        format!("{page}?{}", query.join("&"))
    };
    (is_web(&url) && url.matches("%s").count() == 1 && !url.contains(['{', '}'])).then_some(url)
}

fn tabs(folder: &Path) -> Result<Vec<OpenTab>> {
    let Ok(entries) = fs::read_dir(folder.join("Sessions")) else {
        return Ok(Vec::new());
    };
    let mut files: Vec<(u64, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let time = name.to_str()?.strip_prefix("Session_")?.parse().ok()?;
            Some((time, entry.path()))
        })
        .collect();
    files.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
    // A browser that was only just opened has nothing in the newest one yet.
    for (_, file) in files.into_iter().take(2) {
        let tabs = bytes(&file)?.map(|file| snss::read(&file)).transpose()?;
        if let Some(tabs) = tabs.filter(|tabs| !tabs.is_empty()) {
            return Ok(tabs);
        }
    }
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_searches_lose_what_only_that_browser_knows() {
        for (given, expected) in [
            (
                "{google:baseURL}search?q={searchTerms}&{google:RLZ}{google:originalQueryForSuggestion}sourceid=chrome&ie={inputEncoding}",
                Some("https://www.google.com/search?q=%s"),
            ),
            (
                "{bing:baseURL}search?q={searchTerms}&{bing:cvid}{bing:msb}",
                Some("https://www.bing.com/search?q=%s"),
            ),
            (
                "https://duckduckgo.com/?q={searchTerms}&t=brave",
                Some("https://duckduckgo.com/?q=%s&t=brave"),
            ),
            (
                "https://a.example/find/{searchTerms}",
                Some("https://a.example/find/%s"),
            ),
            (
                "https://a.example/?kind=all&q={searchTerms}&x={new:thing}",
                Some("https://a.example/?kind=all&q=%s"),
            ),
            ("https://a.example/{new:thing}/{searchTerms}", None),
            ("https://a.example/", None),
            ("javascript:alert({searchTerms})", None),
        ] {
            assert_eq!(search_address(given).as_deref(), expected, "{given}");
        }
    }

    #[test]
    fn names_of_profiles_stay_in_their_folder() {
        for name in ["", "..", "../x", "a/b", "a\\b", "C:", "x..y"] {
            assert!(!is_plain(name), "{name}");
        }
        assert!(is_plain("Default") && is_plain("Profile 1"));
    }
}
