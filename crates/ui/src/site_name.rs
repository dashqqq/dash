//! What people call a site: "GitHub", not "github.com".

/// Second-level names below which sites have their own, as in "bbc.co.uk".
const SHARED: [&str; 10] = [
    "co", "com", "org", "net", "ac", "gov", "edu", "or", "ne", "gob",
];
/// Parts of an address that say nothing about the site.
const PLAIN: [&str; 6] = ["www", "m", "mobile", "web", "app", "home"];
/// Names that many sites have. The whole address says more.
const COMMON: [&str; 7] = ["docs", "news", "mail", "blog", "wiki", "gov", "forum"];
/// Longer endings of titles are sentences and not names.
const LONGEST: usize = 24;
const SEPARATORS: [&str; 6] = [" - ", " | ", " – ", " — ", " · ", ": "];

/// `titles` are those of some of its pages. They often contain the name as the site
/// itself writes it. `home` is the title of its first page.
pub fn site_name(host: &str, titles: &[String], home: Option<&str>) -> String {
    let parts: Vec<&str> = host.split('.').collect();
    let is_number = parts
        .iter()
        .all(|part| part.bytes().all(|byte| byte.is_ascii_digit()));
    if parts.len() < 2 || is_number || host.contains([':', '[']) {
        return host.to_owned();
    }
    let last = parts.len() - 1;
    let is_shared = parts[last].len() == 2
        && last >= 2
        && SHARED.contains(&parts[last - 1])
        && !PLAIN.contains(&parts[last - 2]);
    let at = last - 1 - usize::from(is_shared);
    let label = parts[at];
    let below = parts[..at]
        .iter()
        .rev()
        .find(|part| part.len() > 2 && !PLAIN.contains(part));

    // Such as "Docs.rs".
    let whole = parts[at..].concat();
    if let Some(name) = titles.iter().find_map(|title| written(title, &whole)) {
        return name;
    }
    let own = titles.iter().find_map(|title| written(title, label));
    let home = home.filter(|home| {
        home.chars().count() <= LONGEST && !SEPARATORS.iter().any(|it| home.contains(it))
    });
    let label = if COMMON.contains(&label) {
        &parts[at..].join(".")
    } else {
        label
    };
    match (own, below) {
        (Some(name), None) => name,
        (Some(name), Some(below)) => format!("{name} {}", capital(below)),
        (None, below) => {
            ending(titles)
                .or(home.map(str::to_owned))
                .unwrap_or_else(|| match below {
                    Some(below) => format!("{} {}", capital(label), capital(below)),
                    None => capital(label),
                })
        }
    }
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// How a title writes these letters, which may be several words: "stackoverflow" is
/// "Stack Overflow".
fn written(title: &str, wanted: &str) -> Option<String> {
    let wanted: String = wanted.chars().filter(|it| it.is_alphanumeric()).collect();
    let mut before = ' ';
    for (start, first) in title.char_indices() {
        let begins = !before.is_alphanumeric() && first.is_alphanumeric();
        before = first;
        if !begins {
            continue;
        }
        let mut left = wanted.chars().peekable();
        for (at, letter) in title[start..].char_indices() {
            if left.peek().is_none() {
                if letter.is_alphanumeric() {
                    break;
                }
                return tidy(&title[start..start + at]);
            }
            if letter.is_alphanumeric() {
                if !letter.to_lowercase().eq(left.next()) {
                    break;
                }
            } else if !matches!(letter, ' ' | '.' | '-' | '\'' | '&') {
                break;
            }
        }
        // The title ends here, and it must be a whole match.
        let rest: String = title[start..]
            .chars()
            .filter(|it| it.is_alphanumeric())
            .collect();
        if rest.to_lowercase() == wanted {
            return tidy(&title[start..]);
        }
    }
    None
}

fn tidy(name: &str) -> Option<String> {
    let name = name.trim_end_matches(|letter: char| !letter.is_alphanumeric());
    if name.is_empty() {
        None
    } else if name.chars().any(char::is_uppercase) {
        Some(name.to_owned())
    } else {
        Some(capital(name))
    }
}

/// Many sites end every title with their name.
fn ending(titles: &[String]) -> Option<String> {
    let last = |title: &str| {
        let at = SEPARATORS
            .iter()
            .filter_map(|it| Some(title.rfind(it)? + it.len()));
        let name = title[at.max().unwrap_or(0)..].trim();
        (!name.is_empty() && name.chars().count() <= LONGEST).then(|| name.to_owned())
    };
    let names: Vec<String> = titles.iter().filter_map(|title| last(title)).collect();
    let count = |name: &String| names.iter().filter(|other| *other == name).count();
    let best = names.iter().max_by_key(|name| count(name))?;
    (count(best) >= 2).then(|| best.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sites_get_the_names_that_people_use() {
        for (host, titles, name) in [
            ("github.com", &["GitHub · Build software"][..], "GitHub"),
            ("github.com", &["rust-lang/rust: a language"], "Github"),
            (
                "stackoverflow.com",
                &["Newest - Stack Overflow"],
                "Stack Overflow",
            ),
            ("youtube.com", &["(3) YouTube"], "YouTube"),
            ("docs.rs", &["gpui - Docs.rs"], "Docs.rs"),
            ("docs.rs", &[], "Docs.rs"),
            ("en.wikipedia.org", &["Cat - Wikipedia"], "Wikipedia"),
            ("docs.github.com", &["GitHub Docs"], "GitHub Docs"),
            ("bbc.co.uk", &["BBC - Home"], "BBC"),
            ("www.gov.uk", &[], "Gov.uk"),
            (
                "news.ycombinator.com",
                &["Hacker News", "Show HN: dash | Hacker News"],
                "Hacker News",
            ),
            (
                "mail.google.com",
                &["Inbox - Gmail", "Drafts - Gmail"],
                "Gmail",
            ),
            ("example.com", &["Example Domain"], "Example"),
            ("127.0.0.1:8080", &["x"], "127.0.0.1:8080"),
            ("127.0.0.1", &["x"], "127.0.0.1"),
            ("localhost", &["x"], "localhost"),
            ("bücher.example", &["Bücher und mehr"], "Bücher"),
        ] {
            let titles: Vec<String> = titles.iter().map(|&title| title.into()).collect();
            assert_eq!(site_name(host, &titles, None), name, "{host} {titles:?}");
        }
        let named = |home| site_name("news.ycombinator.com", &[], Some(home));
        assert_eq!(named("Hacker News"), "Hacker News");
        assert_eq!(named("News - and more"), "Ycombinator News");
    }
}
