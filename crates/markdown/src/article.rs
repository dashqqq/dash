//! Finds the main article: what is left without menus, side columns and comments.

use crate::Node;

/// Fewer letters are no article.
const ENOUGH: usize = 250;

/// Words in names of things around an article.
const AROUND: [&str; 22] = [
    "advert",
    "banner",
    "breadcrumb",
    "comment",
    "cookie",
    "consent",
    "disqus",
    "footer",
    "menu",
    "navbar",
    "navigation",
    "newsletter",
    "pagination",
    "popup",
    "promo",
    "related",
    "share",
    "sidebar",
    "social",
    "sponsor",
    "subscribe",
    "toolbar",
];

/// Parts that never belong to what someone wants to keep.
pub fn is_around(node: &Node) -> bool {
    if matches!(node.tag(), "nav" | "aside" | "footer" | "form" | "menu") {
        return true;
    }
    let role = node.attribute("role").unwrap_or_default();
    if matches!(
        role,
        "navigation"
            | "complementary"
            | "contentinfo"
            | "search"
            | "banner"
            | "menu"
            | "toolbar"
            | "dialog"
    ) {
        return true;
    }
    // Only in things that hold other things. A paragraph is not left out for its name.
    if !matches!(node.tag(), "div" | "section" | "ul" | "ol") {
        return false;
    }
    let names = node
        .attribute("class")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut names = names.split([' ', '-', '_']).filter(|name| !name.is_empty());
    names.any(|name| {
        let name = name.strip_suffix('s').unwrap_or(name);
        name == "ad" || AROUND.contains(&name)
    })
}

/// The element that holds the article, or the whole page.
pub fn find(page: &Node) -> &Node {
    let all = weigh(page);
    // What the site itself calls the article, if it is one and only one.
    for wanted in ["article", "main"] {
        let mut found = Vec::new();
        named(page, wanted, &mut found);
        let best = found.iter().copied().max_by_key(|node| weigh(node));
        if let Some(best) = best
            && weigh(best) >= ENOUGH
            // A list of many articles is a front page, not an article.
            && (found.len() == 1 || weigh(best) * 2 > all)
        {
            return best;
        }
    }
    // Go down while one child holds nearly all of the text in paragraphs.
    let mut at = page;
    loop {
        let whole = paragraphs(at);
        let next = at.children().iter().filter(|child| !is_around(child));
        let next = next.max_by_key(|child| paragraphs(child));
        match next {
            Some(next)
                if whole >= ENOUGH
                    && paragraphs(next) * 10 >= whole * 9
                    && !matches!(next.tag(), "p" | "blockquote" | "ul" | "ol" | "table") =>
            {
                at = next;
            }
            _ => return at,
        }
    }
}

fn named<'a>(node: &'a Node, wanted: &str, found: &mut Vec<&'a Node>) {
    if is_around(node) {
        return;
    }
    if node.tag() == wanted || node.attribute("role") == Some(wanted) {
        found.push(node);
        return;
    }
    for child in node.children() {
        named(child, wanted, found);
    }
}

/// Letters that belong to the article and are no links.
fn weigh(node: &Node) -> usize {
    match node {
        Node::Text(_) => node.weight(),
        _ if is_around(node) || node.tag() == "a" => 0,
        _ => node.children().iter().map(weigh).sum(),
    }
}

fn paragraphs(node: &Node) -> usize {
    if is_around(node) {
        return 0;
    }
    match node.tag() {
        "" => 0,
        "p" | "pre" | "blockquote" | "li" | "td" | "h1" | "h2" | "h3" => weigh(node),
        _ => node.children().iter().map(paragraphs).sum(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::read;

    fn text() -> String {
        "Some words of the article. ".repeat(20)
    }

    fn found(json: &str) -> String {
        let page = read(json).unwrap();
        let node = find(&page);
        let id = node.attribute("id").unwrap_or_default();
        format!("{} {id}", node.tag())
    }

    #[test]
    fn the_article_is_found_with_and_without_the_help_of_the_site() {
        let text = text();
        let named = format!(
            r#"["body",{{}},["nav",{{}},"{text}"],["div",{{}},["article",{{"id":"a"}},["p",{{}},"{text}"]]],
            ["footer",{{}},"{text}{text}"]]"#
        );
        assert_eq!(found(&named), "article a");
        let plain = format!(
            r#"["body",{{}},["div",{{"class":"site-menu"}},["p",{{}},"{text}{text}"]],
            ["div",{{}},["div",{{"id":"b"}},["p",{{}},"{text}"],["p",{{}},"{text}"]]]]"#
        );
        assert_eq!(found(&plain), "div b");
    }

    #[test]
    fn a_front_page_is_kept_whole() {
        let text = text();
        let one = format!(r#"["article",{{}},["p",{{}},"{text}"]]"#);
        let page = format!(r#"["body",{{}},["div",{{"id":"all"}},{one},{one},{one}]]"#);
        assert_eq!(found(&page), "div all");
        assert_eq!(found(r#"["body",{"id":"x"},["p",{},"short"]]"#), "body x");
    }

    #[test]
    fn names_are_whole_words() {
        let around =
            |class| is_around(&read(&format!(r#"["div",{{"class":"{class}"}}]"#)).unwrap());
        assert!(around("post comments") && around("top_banner") && around("ad"));
        assert!(!around("shadow loaded") && !around("shareholder") && !around("article-body"));
    }
}
