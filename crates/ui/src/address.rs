//! Turns typed text into an address or a search.

use std::borrow::Cow;

/// Where typed words are searched. An address with %s in place of the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchEngine(String);

/// The engines that dash offers. Any other can be typed in.
pub const ENGINES: [(&str, &str); 6] = [
    ("DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("Google", "https://www.google.com/search?q=%s"),
    ("Bing", "https://www.bing.com/search?q=%s"),
    ("Brave Search", "https://search.brave.com/search?q=%s"),
    ("Startpage", "https://www.startpage.com/sp/search?query=%s"),
    ("Ecosia", "https://www.ecosia.org/search?q=%s"),
];

impl Default for SearchEngine {
    fn default() -> Self {
        Self(ENGINES[0].1.into())
    }
}

impl SearchEngine {
    /// `None` if searching with it cannot work.
    pub fn new(address: &str) -> Option<Self> {
        let address = address.trim();
        let host = host_of(authority(address))?;
        let web = address.starts_with("https://")
            || (address.starts_with("http://") && is_loopback(host));
        let parts = address.split("%s").count();
        let clean = !address.contains(|c: char| c.is_whitespace() || c.is_control());
        // The words must not be able to choose the server.
        let safe = !authority(address).contains('%') && !address.contains('@');
        (web && parts == 2 && clean && safe).then(|| Self(address.into()))
    }

    /// From another browser. If dash offers the same one, it is that: without what the
    /// other browser added to say who sent the user.
    pub fn brought(address: &str) -> Option<Self> {
        let engine = Self::new(address)?;
        let same = |known: &str| authority(known) == authority(&engine.0);
        let known = ENGINES.iter().find(|(_, known)| same(known));
        Some(known.map_or(engine.clone(), |(_, known)| Self((*known).into())))
    }

    /// One that the user has typed in or brought, and dash does not know.
    pub fn is_own(&self) -> bool {
        ENGINES.iter().all(|(_, address)| *address != self.0)
    }

    pub fn address(&self) -> &str {
        &self.0
    }

    pub fn name(&self) -> &str {
        let known = ENGINES.iter().find(|(_, address)| *address == self.0);
        known.map_or_else(
            || authority(&self.0).trim_start_matches("www."),
            |(name, _)| name,
        )
    }

    pub fn search(&self, terms: &str) -> String {
        let mut words = String::new();
        for byte in terms.trim().bytes() {
            match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    words.push(byte.into());
                }
                b' ' => words.push('+'),
                _ => words.push_str(&format!("%{byte:02X}")),
            }
        }
        self.0.replace("%s", &words)
    }

    /// Returns the address to open, or `None` for empty input, and for a file on this PC: its path
    /// tells the name of the user and of folders, and may not go to anybody as a search.
    pub fn resolve(&self, input: &str) -> Option<String> {
        if input.trim().is_empty() || is_on_this_pc(input) {
            return None;
        }
        // An address goes to its own site, and only a search goes to somebody else.
        typed_address(input).or_else(|| (!names_a_file(input)).then(|| self.search(input)))
    }
}

/// The address that this text stands for, or `None` if it is not one.
pub fn typed_address(input: &str) -> Option<String> {
    let input = input.trim();
    let lower = input.to_ascii_lowercase();
    if (lower.starts_with("https://") || lower.starts_with("http://"))
        && !input.contains(|it: char| it.is_whitespace() || it.is_control())
    {
        return Some(input.to_owned());
    }
    let host = host_of(input)?;
    let scheme = if is_loopback(host) { "http" } else { "https" };
    Some(format!("{scheme}://{input}"))
}

/// What dash says instead of opening or searching for the path of a file.
pub const NO_FILES: &str = "dash can't open files yet";

/// The same for a path among other words.
pub const NOT_SEARCHED: &str = "A path of this PC is not sent to a search engine";

/// Why dash neither opens nor searches for this, if it doesn't.
pub fn refusal(input: &str) -> Option<&'static str> {
    if is_on_this_pc(input) {
        Some(NO_FILES)
    } else {
        (typed_address(input).is_none() && names_a_file(input)).then_some(NOT_SEARCHED)
    }
}

/// Folders that are the same on every PC, and tell nothing about anybody. People search for them.
const SAME_EVERYWHERE: [&str; 5] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "users",
];

/// Whether there is a path among these words that can tell something about the user: of a folder
/// that not every PC has, of somebody's own folder, or in a network. Also without its drive.
pub fn names_a_file(input: &str) -> bool {
    let lower = input.to_ascii_lowercase().replace('/', "\\");
    let bytes = lower.as_bytes();
    // Nothing that belongs to a longer word: "abc:\", or a web address with its two slashes.
    let begins = |at: usize| {
        let before = lower[..at].chars().next_back();
        before.is_none_or(|it| !it.is_alphanumeric() && !matches!(it, ':' | '\\' | '.' | '-' | '_'))
    };
    let own = |rest: &str| {
        let same = SAME_EVERYWHERE.iter().find(|&&it| {
            let after = rest.strip_prefix(it).map(|rest| rest.chars().next());
            after.is_some_and(|next| next.is_none_or(|it| !it.is_alphanumeric()))
        });
        match same {
            // Somebody's folder.
            Some(&"users") => named(rest.strip_prefix("users\\").unwrap_or_default()),
            Some(_) => false,
            None => named(rest),
        }
    };
    let is_there = |mark: &str, test: &dyn Fn(usize, &str) -> bool| {
        let places = lower.match_indices(mark);
        places
            .into_iter()
            .any(|(at, _)| test(at, &lower[at + mark.len()..]))
    };
    let on_a_drive = is_there(":\\", &|at, rest| {
        at > 0 && bytes[at - 1].is_ascii_alphabetic() && begins(at - 1) && own(rest)
    });
    // What was written with \ and not with /, or it would be a web address without its scheme.
    let in_the_network = input.match_indices("\\\\").any(|(at, _)| {
        begins(at)
            && input[at + 2..]
                .split_once('\\')
                .is_some_and(|(name, rest)| named(name) && named(rest))
    });
    let without_drive = is_there("users\\", &|at, rest| {
        let slash = lower[..at].ends_with('\\');
        begins(at - usize::from(slash)) && input[at..].contains('\\') && named(rest)
            || slash && begins(at - 1) && named(rest)
    });
    let is_file_address = is_there("file:\\\\", &|at, _| begins(at));
    let is_filled_in = is_there("%userprofile%\\", &|_, rest| named(rest))
        || is_there("$env:", &|_, rest| {
            let folder = rest.trim_start_matches(|it: char| it.is_alphanumeric() || it == '_');
            folder.strip_prefix('\\').is_some_and(named)
        });
    on_a_drive || in_the_network || without_drive || is_file_address || is_filled_in
}

fn named(rest: &str) -> bool {
    rest.starts_with(|it: char| it.is_alphanumeric() || matches!(it, '_' | '$' | '.'))
}

/// Whether this is the place of a file or a folder, on this PC or in its network. In quotes, as
/// Explorer copies it, and also if it is only half typed.
pub fn is_on_this_pc(input: &str) -> bool {
    // Windows itself puts a letter that nobody can see before some paths that it shows.
    let around = |it: char| {
        it.is_whitespace()
            || it.is_control()
            || matches!(it, '"' | '\'' | '`' | '<' | '(' | '[' | '\u{ab}' | '\u{bb}')
            || matches!(it, '\u{200b}'..='\u{200f}' | '\u{2018}'..='\u{201f}')
            || matches!(it, '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    let path = input.trim_matches(around);
    let mut letters = path.chars();
    let (first, second, third) = (letters.next(), letters.next(), letters.next());
    let is_slash = |it: Option<char>| matches!(it, Some('\\' | '/'));
    let lower = path.to_ascii_lowercase();
    // C: and C:\ and C:/, but not "c: what does it mean".
    let on_a_drive = first.is_some_and(|it| it.is_ascii_alphabetic())
        && second == Some(':')
        && (third.is_none() || is_slash(third) || path.contains('\\'));
    let is_file_address = ["file:", "view-source:file:"]
        .iter()
        .any(|it| lower.starts_with(it));
    // \\server\folder, //server/folder, \folder, .\file, ..\file and ~\file.
    let in_the_network = first == Some('/') && second == Some('/') && third.is_some();
    let from_here = ["\\", ".\\", "..\\", "~\\"]
        .iter()
        .any(|it| path.starts_with(it));
    // %USERPROFILE%\file and $env:TEMP\file.
    let start = path.split(['\\', '/']).next().unwrap_or_default();
    let is_filled_in = start.len() > 2 && start.starts_with('%') && start.ends_with('%')
        || lower.starts_with("$env:");
    on_a_drive || is_file_address || in_the_network || from_here || is_filled_in
}

/// What Ctrl+Enter makes of one word. Anything else stays what it is.
pub fn completed(input: &str) -> Option<String> {
    let word = input.trim();
    let fits = |it: char| it.is_ascii_alphanumeric() || it == '-';
    let is_name = word.chars().all(fits) && !word.starts_with('-') && !word.ends_with('-');
    (!word.is_empty() && is_name).then(|| format!("https://www.{word}.com"))
}

/// The host in `host[:port][/path]`, if the text has that shape.
fn host_of(input: &str) -> Option<&str> {
    if input.contains(|it: char| it.is_whitespace() || it.is_control()) {
        return None;
    }
    let authority = input.split(['/', '?', '#']).next()?;
    let host = match authority.split_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host,
        Some(_) => return None,
        None => authority,
    };
    let valid = !host.is_empty()
        && !host.starts_with(['.', '-'])
        && !host.contains("..")
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || c == '.' || c == '-');
    let dotted = host.trim_end_matches('.').contains('.');
    (valid && (dotted || host.eq_ignore_ascii_case("localhost"))).then_some(host)
}

/// The `host[:port]` of a full address, without any user name.
pub fn authority(url: &str) -> &str {
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
}

/// As dash shows it: without a user name, which can look like the site (`https://bank@evil`).
pub fn shown(url: &str) -> Cow<'_, str> {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.into();
    };
    let place = without_name(rest);
    match place.len() == rest.len() {
        true => url.into(),
        false => format!("{scheme}://{place}").into(),
    }
}

fn without_name(rest: &str) -> &str {
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let at = rest[..end].rfind('@').map_or(0, |at| at + 1);
    &rest[at..]
}

/// Without the parts that every address has.
pub fn short(url: &str) -> &str {
    let rest = url
        .split_once("://")
        .map_or(url, |(_, rest)| without_name(rest));
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    rest.strip_suffix('/').unwrap_or(rest)
}

/// The host of a whole address.
pub fn host_in(url: &str) -> &str {
    let rest = url.split_once("://").map_or("", |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    host(authority.rsplit('@').next().unwrap_or_default())
}

/// The host without its port or IPv6 brackets.
pub fn host(authority: &str) -> &str {
    if let Some((host, _)) = authority
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
    {
        return host;
    }
    authority.split(':').next().unwrap_or_default()
}

pub fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(input: &str) -> Option<String> {
        SearchEngine::default().resolve(input)
    }

    #[test]
    fn addresses_are_opened() {
        let cases = [
            ("https://a.example/x?y=1", "https://a.example/x?y=1"),
            ("github.com", "https://github.com"),
            (" docs.rs/gpui ", "https://docs.rs/gpui"),
            ("localhost:8080/x", "http://localhost:8080/x"),
            ("127.0.0.1:80", "http://127.0.0.1:80"),
        ];
        for (input, expected) in cases {
            assert_eq!(resolve(input).as_deref(), Some(expected), "{input}");
        }
    }

    #[test]
    fn a_path_among_words_is_not_searched_for() {
        for input in [
            r"open C:\Users\mira\letter.docx please",
            "why is C:/Users/mira/letter.docx locked",
            r"error in (D:\Private\taxes 2026.xlsx)",
            r"copy \\attic\photos\2019 to a stick",
            r"what is \Users\mira\AppData",
            r"delete Users\mira\Desktop\old.txt",
            "see /Users/mira/notes.txt",
            "open file:///C:/Users/mira/x.pdf now",
            r"where is %USERPROFILE%\Desktop\x",
            r"clean $env:TEMP\mira",
        ] {
            assert!(names_a_file(input), "{input}");
            assert_eq!(resolve(input), None, "{input}");
            assert!(refusal(input).is_some(), "{input}");
        }
        for input in [
            r"what is C:\Windows\System32\svchost.exe",
            r"C++ and C:\ drive full",
            r"can I delete C:\Program Files (x86)\Common Files",
            "what is in C:/Users",
            "users/groups in linux",
            "active users per month",
            "https://a.example/users/mira",
            "a.example/users/mira",
            "see https://a.example/users/mira and tell me",
            r"regex \d+\s*",
            r"latex \\ newline",
            "1:\\2",
            "and/or, he/she",
            "what does file: mean",
            "%appdata% meaning",
            r"what is %APPDATA%\Microsoft",
            "powershell $env:PATH empty",
        ] {
            assert!(!names_a_file(input), "{input}");
            assert!(resolve(input).is_some(), "{input}");
        }
    }

    /// The search engine got the name of the user and of the folders (review 2, 26 December).
    #[test]
    fn a_path_is_never_a_search() {
        for input in [
            r"C:\Users\me\Desktop\test.pdf",
            r#""C:\Users\me\my file.pdf""#,
            r#" "C:\a b.pdf" "C:\c.pdf" "#,
            "\u{202a}C:\\Users\\me\\test.pdf",
            "“d:/things/x.png”",
            "c:",
            "C:\\",
            r"c:notes\x.txt",
            r"\\server\share\x.docx",
            r"\\?\C:\x",
            "\\\\",
            "//server/share",
            "file:///C:/Users/me/test.pdf",
            "FILE://server/share",
            "file:",
            "view-source:file:///C:/x.html",
            r"%USERPROFILE%\Desktop",
            "%TEMP%",
            r"$env:TEMP\x",
            r"..\x.pdf",
            r"~\x.pdf",
            r"\Users\me",
        ] {
            assert!(is_on_this_pc(input), "{input}");
            assert_eq!(resolve(input), None, "{input}");
        }
        for input in [
            "a: b",
            "c:x",
            "what is C:\\Windows",
            "https://a.example/C:/x",
            "a.example/file:",
            "files",
            "file system",
            "50% off",
            "% of 20",
            "//",
            "/ slash",
            "1:2",
            "é:\\",
        ] {
            assert!(!is_on_this_pc(input), "{input}");
            assert!(resolve(input).is_some(), "{input}");
        }
    }

    #[test]
    fn one_word_becomes_an_address() {
        assert_eq!(
            completed(" dash-1 ").as_deref(),
            Some("https://www.dash-1.com")
        );
        for input in [
            "",
            "two words",
            "a.example",
            "-a",
            "a/b",
            "é",
            "a:80",
            "a@b",
        ] {
            assert_eq!(completed(input), None, "{input}");
        }
    }

    /// Found by the fuzzer. Windows ends a text at the first zero, so dash would have shown one
    /// address and opened another.
    #[test]
    fn an_address_has_no_invisible_letters() {
        for input in [
            "https://a\0.example",
            "a.example/\0b",
            "https://a.example/\u{7f}",
            "a.example/\u{1b}",
        ] {
            assert_eq!(typed_address(input), None, "{input:?}");
        }
    }

    #[test]
    fn a_name_in_front_does_not_pass_for_the_site() {
        for (url, seen, brief) in [
            (
                "https://bank.example@evil.example/a@b",
                "https://evil.example/a@b",
                "evil.example/a@b",
            ),
            (
                "https://bank.example:443@evil.example",
                "https://evil.example",
                "evil.example",
            ),
            (
                "https://a@b@evil.example/",
                "https://evil.example/",
                "evil.example",
            ),
            (
                "https://a.example/x@y",
                "https://a.example/x@y",
                "a.example/x@y",
            ),
            (
                "https://a.example?x@y",
                "https://a.example?x@y",
                "a.example?x@y",
            ),
            ("about:blank", "about:blank", "about:blank"),
        ] {
            assert_eq!(shown(url), seen);
            assert_eq!(short(url), brief);
        }
    }

    #[test]
    fn everything_else_is_searched() {
        for input in [
            "rust",
            "what is a.b",
            "javascript:alert(1.2)",
            "data:text/html,a.b",
            "a..b",
            "https://a b.example",
        ] {
            let url = resolve(input).unwrap();
            assert!(url.starts_with("https://duckduckgo.com/?q="), "{input}");
        }
    }

    #[test]
    fn searches_are_encoded() {
        let search = |words| SearchEngine::default().search(words);
        assert_eq!(search("a&b c"), "https://duckduckgo.com/?q=a%26b+c");
        assert_eq!(search("é"), "https://duckduckgo.com/?q=%C3%A9");
        assert_eq!(search("%s"), "https://duckduckgo.com/?q=%25s");
    }

    #[test]
    fn only_a_usable_search_address_is_taken() {
        for (name, address) in ENGINES {
            assert_eq!(SearchEngine::new(address).unwrap().name(), name);
        }
        let own = SearchEngine::new(" https://www.find.example/a?b=%s&c=d ").unwrap();
        assert_eq!(own.name(), "find.example");
        assert_eq!(own.search("x y"), "https://www.find.example/a?b=x+y&c=d");
        assert!(SearchEngine::new("http://localhost:8080/?q=%s").is_some());
        for bad in [
            "",
            "https://find.example/",
            "http://find.example/?q=%s",
            "https://%s.example/",
            "https://find.example@%s/",
            "https://a.example/%s/%s",
            "javascript:alert(%s)",
            "https://a.example/ ?q=%s",
        ] {
            assert_eq!(SearchEngine::new(bad), None, "{bad}");
        }
    }

    #[test]
    fn authorities_are_found() {
        assert_eq!(authority("https://a.example:8/x@y"), "a.example:8");
        assert_eq!(authority("https://user:pw@b.example?q"), "b.example");
        assert_eq!(authority("about:blank"), "");
        assert_eq!(host("a.example:8"), "a.example");
        assert_eq!(host("[::1]:8"), "::1");
        assert_eq!(short("https://www.a.example/b/"), "a.example/b");
    }

    #[test]
    fn blank_input_does_nothing() {
        assert_eq!(resolve("  "), None);
    }
}
