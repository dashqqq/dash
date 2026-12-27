//! The HTML file that browsers use to pass bookmarks on. It is read as text:
//! nothing in it is ever shown as a page or run.

use std::fmt::Write;

use storage::{Bookmark, BookmarkId};

/// Larger files are not lists of bookmarks.
pub const LARGEST: u64 = 64 * 1024 * 1024;

/// Links and folders of one file. The list of dash stays quick with so many.
pub const MOST: usize = 50_000;
const LONGEST_ADDRESS: usize = 32 * 1024;
const LONGEST_TITLE: usize = 1000;

#[derive(Debug, PartialEq)]
pub enum Refused {
    /// It does not look like a file with bookmarks.
    Other,
    TooMany,
}

#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    /// Folders come before what they contain.
    pub bookmarks: Vec<Bookmark>,
    /// Entries that are not web addresses, such as scripts and settings pages.
    pub skipped: usize,
}

/// Reads an exported file. The first bookmark is the folder for all others.
pub fn read(html: &str, folder_name: &str, now: i64) -> Result<Imported, Refused> {
    let mut result = Imported::default();
    let mut next = -1;
    let mut add = |result: &mut Imported, folder, title: String, url, added| {
        let id = BookmarkId(next);
        next -= 1;
        result.bookmarks.push(Bookmark {
            id,
            folder,
            title,
            url,
            added,
        });
        id
    };
    let top = add(&mut result, None, folder_name.into(), None, now);
    // Folders that are open, and the one whose list is about to begin.
    let mut open = vec![top];
    let mut named = None;
    let mut found_list = false;
    let mut rest = html;
    while let Some((_, after)) = rest.split_once('<') {
        let (tag, after) = split_tag(after);
        rest = after;
        let name = tag.split([' ', '\t', '\r', '\n']).next().unwrap_or("");
        let title = |rest: &str| {
            let text = rest.split('<').next().unwrap_or("");
            let text = unescape(text);
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            match text.char_indices().nth(LONGEST_TITLE) {
                Some((end, _)) => text[..end].to_owned(),
                None => text,
            }
        };
        let added = || {
            attribute(tag, "add_date")
                .and_then(|date| date.parse().ok())
                .unwrap_or(now)
        };
        let here = *open.last().unwrap_or(&top);
        match name.to_ascii_lowercase().as_str() {
            "dl" => {
                found_list = true;
                open.push(named.take().unwrap_or(here));
            }
            "/dl" if open.len() > 1 => {
                open.pop();
            }
            "h3" => {
                let folder = add(&mut result, Some(here), title(rest), None, added());
                named = Some(folder);
            }
            "a" => match attribute(tag, "href") {
                Some(url) if is_web(&url) && url.len() <= LONGEST_ADDRESS => {
                    let title = Some(title(rest)).filter(|title| !title.is_empty());
                    let title = title.unwrap_or_else(|| url.clone());
                    add(&mut result, Some(here), title, Some(url), added());
                }
                _ => result.skipped += 1,
            },
            _ => {}
        }
        // The first is the folder for all others.
        if result.bookmarks.len() > MOST + 1 {
            return Err(Refused::TooMany);
        }
    }
    if found_list {
        Ok(result)
    } else {
        Err(Refused::Other)
    }
}

pub fn is_web(url: &str) -> bool {
    let start = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    start.starts_with("https://") || start.starts_with("http://")
}

/// Splits at the end of a tag, which is not a ">" inside quotes.
fn split_tag(text: &str) -> (&str, &str) {
    let mut quoted = false;
    for (index, byte) in text.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b'>' if !quoted => return (&text[..index], &text[index + 1..]),
            _ => {}
        }
    }
    // A tag that never ends: ignore the rest.
    (text, "")
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        let (before, after) = rest.split_once('=')?;
        let found = before.rsplit([' ', '\t', '\r', '\n']).next()?;
        let (value, after) = match after.strip_prefix('"') {
            Some(after) => after.split_once('"')?,
            None => after.split_once(' ').unwrap_or((after, "")),
        };
        if found.eq_ignore_ascii_case(name) {
            return Some(unescape(value));
        }
        rest = after;
    }
}

fn unescape(text: &str) -> String {
    let mut plain = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        plain.push_str(before);
        let named = after.get(..after.len().min(10)).unwrap_or(after);
        let letter = named.split_once(';').and_then(|(name, _)| {
            let letter = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let number = match number.strip_prefix(['x', 'X']) {
                        Some(number) => u32::from_str_radix(number, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(number).filter(|letter| !letter.is_control())?
                }
            };
            Some((letter, name.len() + 1))
        });
        rest = match letter {
            Some((letter, length)) => {
                plain.push(letter);
                &after[length..]
            }
            None => {
                plain.push('&');
                after
            }
        };
    }
    plain.push_str(rest);
    plain
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The file that Chrome, Edge and Firefox can import.
pub fn write(bookmarks: &[Bookmark]) -> String {
    let mut html = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n",
    );
    write_folder(&mut html, bookmarks, None, 0);
    html
}

fn write_folder(html: &mut String, all: &[Bookmark], folder: Option<BookmarkId>, depth: usize) {
    // Two folders inside each other would never end.
    if depth > 64 {
        return;
    }
    let indent = "    ".repeat(depth);
    let _ = writeln!(html, "{indent}<DL><p>");
    for bookmark in all.iter().filter(|bookmark| bookmark.folder == folder) {
        let (title, added) = (escape(&bookmark.title), bookmark.added);
        match &bookmark.url {
            Some(url) => {
                let url = escape(url);
                let _ = writeln!(
                    html,
                    "{indent}    <DT><A HREF=\"{url}\" ADD_DATE=\"{added}\">{title}</A>"
                );
            }
            None => {
                let _ = writeln!(
                    html,
                    "{indent}    <DT><H3 ADD_DATE=\"{added}\">{title}</H3>"
                );
                write_folder(html, all, Some(bookmark.id), depth + 1);
            }
        }
    }
    let _ = writeln!(html, "{indent}</DL><p>");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape that Chrome and Edge write, with made-up entries.
    const EXPORT: &str = r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<!-- This is an automatically generated file. -->
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><H3 ADD_DATE="1600000000" LAST_MODIFIED="0" PERSONAL_TOOLBAR_FOLDER="true">Favorites bar</H3>
    <DL><p>
        <DT><A HREF="https://a.example/?x=1&amp;y=2" ADD_DATE="1600000001" ICON="data:image/png;base64,AA>A=">Tom &amp; Jerry &#39;s &lt;b&gt;</A>
        <DT><H3 ADD_DATE="1600000002">Work</H3>
        <DL><p>
            <DT><A HREF="http://b.example/">Größe</A>
        </DL><p>
        <DT><A HREF="javascript:alert(1)">Script</A>
        <DT><A HREF="edge://settings">Settings</A>
    </DL><p>
    <DT><A HREF="https://c.example/"></A>
</DL><p>
"#;

    fn tree(bookmarks: &[Bookmark], folder: Option<BookmarkId>) -> String {
        let inside = bookmarks.iter().filter(|it| it.folder == folder);
        let inside = inside.map(|it| match &it.url {
            Some(url) => format!("{}={url}", it.title),
            None => format!("{}[{}]", it.title, tree(bookmarks, Some(it.id))),
        });
        inside.collect::<Vec<_>>().join(", ")
    }

    #[test]
    fn an_exported_file_keeps_its_folders() {
        let imported = read(EXPORT, "Imported", 7).unwrap();
        assert_eq!(
            tree(&imported.bookmarks, None),
            "Imported[Favorites bar[Tom & Jerry 's <b>=https://a.example/?x=1&y=2, \
             Work[Größe=http://b.example/]], https://c.example/=https://c.example/]"
        );
        assert_eq!(imported.skipped, 2);
        assert_eq!(imported.bookmarks[2].added, 1_600_000_001);
        assert_eq!(imported.bookmarks.last().unwrap().added, 7);
    }

    #[test]
    fn what_dash_writes_can_be_read_again() {
        let first = read(EXPORT, "Top", 7).unwrap().bookmarks;
        let again = read(&write(&first), "Again", 7).unwrap().bookmarks;
        let expected = format!("Again[{}]", tree(&first, None));
        assert_eq!(tree(&again, None), expected);
    }

    #[test]
    fn other_files_are_refused_and_damaged_ones_are_harmless() {
        assert_eq!(read("just text", "x", 0), Err(Refused::Other));
        assert_eq!(
            read("<html><a href=\"https://a.example/\">a</a>", "x", 0),
            Err(Refused::Other)
        );
        for end in 0..EXPORT.len() {
            if EXPORT.is_char_boundary(end) {
                let _ = read(&EXPORT[..end], "x", 0);
            }
        }
        read(
            "<DL></DL></DL></DL><DT><A HREF=\"https://a.example/\">&#xZ;&",
            "x",
            0,
        )
        .unwrap();
    }

    #[test]
    fn a_large_file_is_read_at_once() {
        let entry = "<DT><A HREF=\"https://a.example/\" ADD_DATE=\"1\">Title</A>\n";
        let html = format!("<DL><p>{}</DL>", entry.repeat(20_000));
        let start = std::time::Instant::now();
        assert_eq!(read(&html, "x", 0).unwrap().bookmarks.len(), 20_001);
        assert!(start.elapsed().as_secs() < 5);
        let html = format!("<DL><p>{}</DL>", entry.repeat(MOST + 1));
        assert_eq!(read(&html, "x", 0), Err(Refused::TooMany));
        let html = format!("<DL><p>{}</DL>", entry.repeat(MOST));
        assert_eq!(read(&html, "x", 0).unwrap().bookmarks.len(), MOST + 1);
        let long = "x".repeat(40_000);
        let html = format!("<DL><A HREF=\"https://a.example/{long}\">a</A><H3>{long}</H3></DL>");
        let read = read(&html, "x", 0).unwrap();
        assert_eq!((read.skipped, read.bookmarks[1].title.len()), (1, 1000));
    }
}
