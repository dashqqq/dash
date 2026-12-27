//! Links that belong to another program, such as `mailto:`. The user is always asked first.

/// Those that the engine deals with itself. Any other one leads out of the browser.
const OWN: [&str; 16] = [
    "about",
    "blob",
    "chrome",
    "chrome-error",
    "chrome-extension",
    "chrome-untrusted",
    "data",
    "devtools",
    "edge",
    "extension",
    "file",
    "filesystem",
    "http",
    "https",
    "javascript",
    "view-source",
];

/// Longer ones do not get through to a program in other browsers either.
const LONGEST: usize = 2048;

/// Never given to Windows, whoever asks. Pages belong to dash, and the others reach into the PC, or
/// have been used to attack it. Chromium refuses most of them too.
const REFUSED: [&str; 40] = [
    "about",
    "afp",
    "blob",
    "chrome",
    "chrome-extension",
    "content",
    "data",
    "disk",
    "disks",
    "edge",
    "file",
    "filesystem",
    "ftp",
    "hcp",
    "help",
    "http",
    "https",
    "ie.http",
    "its",
    "javascript",
    "local",
    "mhtml",
    "mk",
    "ms-appinstaller",
    "ms-cxh",
    "ms-cxh-full",
    "ms-help",
    "ms-its",
    "ms-msdt",
    "ms-officecmd",
    "nntp",
    "res",
    "search",
    "search-ms",
    "shell",
    "vbscript",
    "view-source",
    "vnd.ms.radio",
    "ws",
    "wss",
];

/// The part before the colon, in small letters, if another program may get this address.
pub fn scheme(url: &str) -> Option<String> {
    let (scheme, _) = url.split_once(':')?;
    let scheme = scheme.to_ascii_lowercase();
    let fits = |it: char| it.is_ascii_alphanumeric() || matches!(it, '+' | '-' | '.');
    // One letter would be a drive.
    let is_name = (2..=40).contains(&scheme.len())
        && scheme.starts_with(|it: char| it.is_ascii_alphabetic())
        && scheme.chars().all(fits);
    let is_plain = |it: char| !it.is_control() && !it.is_whitespace() && it != '"';
    let is_safe = url.len() <= LONGEST && url.chars().all(is_plain);
    (is_name && is_safe && !REFUSED.contains(&scheme.as_str())).then_some(scheme)
}

/// Whether the engine would look for another program, or say that there is none.
pub(crate) fn leads_out(url: &str) -> bool {
    url.split_once(':').is_some_and(|(scheme, _)| {
        let scheme = scheme.trim_start().to_ascii_lowercase();
        !scheme.is_empty() && !scheme.contains('/') && !OWN.contains(&scheme.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_web_stays_here() {
        for url in [
            "",
            "https://a.example/x:y",
            "HTTP://a.example",
            "about:blank",
            "about:srcdoc",
            "blob:https://a.example/1",
            "data:text/html,x",
            "javascript:void 0",
            "chrome-extension://x/y.html",
            "file:///C:/x",
        ] {
            assert!(!leads_out(url), "{url}");
        }
        for url in ["mailto:x", "Tel:1", "nobody-has-this:x", "search-ms:x"] {
            assert!(leads_out(url), "{url}");
        }
    }

    #[test]
    fn only_other_programs_are_offered() {
        for (url, name) in [
            ("mailto:a@b.example?subject=x%20y", "mailto"),
            ("ZoomMtg://zoom.example/join?confno=1", "zoommtg"),
            ("web+thing:x", "web+thing"),
        ] {
            assert_eq!(scheme(url).as_deref(), Some(name));
        }
        for url in [
            "",
            "mailto",
            ":x",
            "C:\\Windows\\System32\\calc.exe",
            "c:x",
            "file:///C:/x.exe",
            "FILE://server/x",
            "https://a.example",
            "javascript:alert(1)",
            "search-ms:query=x&crumb=location:x",
            "ms-msdt:/id",
            "shell:startup",
            "mailto:a@b.example\" /x",
            "mailto:a b",
            "mailto:a\0b",
            "mail to:x",
            "é:x",
        ] {
            assert_eq!(scheme(url), None, "{url}");
        }
        assert_eq!(scheme(&format!("mailto:{}", "a".repeat(3000))), None);
    }
}
