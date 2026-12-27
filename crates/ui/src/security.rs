//! What the address bar may claim about a page's connection.

use std::collections::HashSet;

use crate::address;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    /// Nothing to claim: a blank tab, a page that is part of the engine, or an
    /// encrypted address whose server has not been verified yet.
    Neutral,
    /// Encrypted, with a certificate the engine accepted.
    Encrypted,
    /// Served by this computer.
    Local,
    NotSecure,
    /// Encrypted, but the engine warned about the certificate.
    BadCertificate,
}

/// `arrived` is the address of the content on screen, empty for none. An address
/// alone proves nothing: the lock waits until its server has answered.
///
/// `warned` holds the hosts with certificate warnings since dash started. A host
/// stays there, so continuing past the warning never earns a lock.
pub fn of(url: &str, arrived: &str, warned: &HashSet<String>) -> Security {
    let authority = address::authority(url);
    match url.split(':').next().unwrap_or_default() {
        "" | "about" | "edge" => Security::Neutral,
        "https" if warned.contains(authority) => Security::BadCertificate,
        "https" if arrived.starts_with("https:") && address::authority(arrived) == authority => {
            Security::Encrypted
        }
        "https" => Security::Neutral,
        "http" if address::is_loopback(address::host(authority)) => Security::Local,
        _ => Security::NotSecure,
    }
}

/// What stands at the start of the address bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The bar holds what the user types, or nothing. That is not where the page is from,
    /// so nothing may be said about it.
    Search,
    Page(Security),
}

/// `shown` is the text in the bar. Only the page's own address gets a claim beside it.
pub fn mark(shown: &str, url: &str, arrived: &str, warned: &HashSet<String>) -> Mark {
    if shown.is_empty() || shown != crate::address::shown(url) {
        return Mark::Search;
    }
    Mark::Page(of(url, arrived, warned))
}

impl Security {
    /// Text beside the address, for everything the user should notice.
    pub fn label(self) -> &'static str {
        match self {
            Self::Neutral | Self::Encrypted => "",
            Self::Local => "This PC",
            Self::NotSecure => "Not secure",
            Self::BadCertificate => "Certificate problem",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_match_the_connection() {
        let warned = HashSet::from(["bad.example".to_owned()]);
        let cases = [
            ("", Security::Neutral),
            ("about:blank", Security::Neutral),
            ("https://a.example/", Security::Encrypted),
            ("https://bad.example/x", Security::BadCertificate),
            ("https://bad.example.org/x", Security::Encrypted),
            ("http://a.example/", Security::NotSecure),
            ("http://localhost:80/", Security::Local),
            ("http://[::1]:80/", Security::Local),
            ("http://localhost@evil.example/", Security::NotSecure),
            ("http://localhost.evil.example/", Security::NotSecure),
            ("data:text/html,https://a", Security::NotSecure),
        ];
        for (url, expected) in cases {
            assert_eq!(of(url, url, &warned), expected, "{url}");
        }
    }

    #[test]
    fn nothing_is_claimed_beside_typed_text() {
        let warned = HashSet::from(["bad.example".to_owned()]);
        let url = "https://a.example/";
        let page = Mark::Page(Security::Encrypted);
        assert_eq!(mark(url, url, url, &warned), page);
        for typed in [
            "",
            "r",
            "https://a.example",
            "https://bank.example/",
            " https://a.example/",
        ] {
            assert_eq!(mark(typed, url, url, &warned), Mark::Search, "{typed}");
        }
        let bad = "https://bad.example/";
        let problem = Mark::Page(Security::BadCertificate);
        assert_eq!(mark(bad, bad, bad, &warned), problem);
        assert_eq!(mark("bad", bad, bad, &warned), Mark::Search);
        // Typing the address of a site with a problem says nothing about this page.
        assert_eq!(mark(bad, url, url, &warned), Mark::Search);
        assert_eq!(mark("", "", "", &warned), Mark::Search);
    }

    #[test]
    fn the_lock_waits_for_the_server() {
        let warned = HashSet::new();
        let url = "https://a.example/";
        assert_eq!(of(url, "", &warned), Security::Neutral);
        assert_eq!(of(url, "https://b.example/", &warned), Security::Neutral);
        assert_eq!(of(url, "http://a.example/", &warned), Security::Neutral);
        assert_eq!(of(url, "https://a.example/x", &warned), Security::Encrypted);
    }
}
