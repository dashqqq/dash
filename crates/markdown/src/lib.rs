//! Turns a page into Markdown: only its main article, with real tables and full addresses.
//!
//! The page is untrusted. It arrives as a plain tree of names and text, everything in it is
//! limited, only web addresses become links, and text cannot turn into Markdown or HTML of
//! its own.

mod article;
mod tree;
mod write;

pub use tree::Node;

/// What to say above the text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub title: String,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The main article, with its title and address above it.
    Page,
    /// Everything given, and nothing more.
    Selection,
}

/// `json` is what the engine's script says about the page. `None` if it is not readable or
/// has no text.
pub fn convert(json: &str, source: &Source, part: Part) -> Option<String> {
    let tree = tree::read(json)?;
    let body = match part {
        Part::Page => write::markdown(article::find(&tree)),
        Part::Selection => write::markdown(&tree),
    };
    if body.trim().is_empty() {
        return None;
    }
    if part == Part::Selection {
        return Some(body);
    }
    let title = write::one_line(&source.title);
    let mut out = String::new();
    // Many articles begin with their title.
    let has_title = body.starts_with("# ");
    if !title.is_empty() && !has_title {
        out += &format!("# {title}\n\n");
    }
    match write::address(&source.url) {
        Some(url) if has_title => {
            // Under the title, not above it.
            let (first, rest) = body.split_once('\n').unwrap_or((&body, ""));
            out += &format!("{first}\n\nSource: <{url}>\n{rest}");
        }
        Some(url) => out += &format!("Source: <{url}>\n\n{body}"),
        None => out += &body,
    }
    Some(out)
}

/// A file name for a title, without the ending.
pub fn file_name(title: &str) -> String {
    const LONGEST: usize = 80;
    /// Names that Windows keeps for devices.
    const DEVICES: [&str; 22] = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    // Characters that turn the reading direction could hide the real ending.
    let odd = |letter: char| {
        letter.is_control()
            || r#"<>:"/\|?*"#.contains(letter)
            || matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    let clean: String = title
        .chars()
        .map(|letter| if odd(letter) { ' ' } else { letter })
        .collect();
    let words = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(LONGEST).collect();
    let name = short.trim_matches([' ', '.']);
    let device = name.split('.').next().unwrap_or_default().trim_end();
    if name.is_empty() || DEVICES.contains(&device.to_ascii_lowercase().as_str()) {
        return "Page".into();
    }
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Source {
        Source {
            title: "A *title*".into(),
            url: "https://a.example/x?y=1".into(),
        }
    }

    #[test]
    fn a_page_gets_its_title_and_address() {
        let long = "word ".repeat(80);
        let page = format!(r#"["body",{{}},["main",{{}},["p",{{}},"{long}"]]]"#);
        let text = convert(&page, &source(), Part::Page).unwrap();
        assert!(text.starts_with("# A \\*title\\*\n\nSource: <https://a.example/x?y=1>\n\nword"));
        // Not twice.
        let page = format!(r#"["body",{{}},["main",{{}},["h1",{{}},"Own"],["p",{{}},"{long}"]]]"#);
        let text = convert(&page, &source(), Part::Page).unwrap();
        assert!(
            text.starts_with("# Own\n\nSource: <https://a.example/x?y=1>\n\nword"),
            "{text}"
        );
    }

    #[test]
    fn a_selection_is_only_itself_and_nothing_is_nothing() {
        let some = convert(
            r#"["div",{},"a ",["b",{},"b"]]"#,
            &source(),
            Part::Selection,
        );
        assert_eq!(some.as_deref(), Some("a **b**\n"));
        for empty in [r#"["div",{},"  "]"#, "", "{", "7", "[]", r#"["div"]"#] {
            assert_eq!(convert(empty, &source(), Part::Selection), None, "{empty}");
        }
    }

    #[test]
    fn titles_become_safe_file_names() {
        for (title, name) in [
            ("Red panda - Wikipedia", "Red panda - Wikipedia"),
            ("a/b\\c:d*e?", "a b c d e"),
            ("..\\..\\x", "x"),
            ("con", "Page"),
            ("NUL.txt", "Page"),
            ("", "Page"),
            ("...", "Page"),
            ("photo\u{202e}gpj.exe", "photo gpj.exe"),
        ] {
            assert_eq!(file_name(title), name);
        }
        assert_eq!(file_name(&"ä".repeat(500)).chars().count(), 80);
    }
}
