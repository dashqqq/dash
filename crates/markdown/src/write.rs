//! Writes a tree as Markdown (CommonMark with the tables of GitHub).

use crate::{Node, article::is_around};

/// Lists and quotes inside each other beyond this are written flat.
const NESTED: usize = 12;
const COLUMNS: usize = 60;
const ROWS: usize = 5000;
const LONGEST_ADDRESS: usize = 4000;

/// Where the text goes, which decides what a line break is.
#[derive(Clone, Copy, Default)]
struct Place {
    bold: bool,
    italic: bool,
    /// Inside a link there can be no other link.
    link: bool,
    /// Everything on one line: a heading or a cell of a table.
    line: bool,
    cell: bool,
    nested: usize,
}

pub fn markdown(node: &Node) -> String {
    let mut out = Vec::new();
    blocks(std::slice::from_ref(node), Place::default(), &mut out);
    if out.is_empty() {
        return String::new();
    }
    out.join("\n\n") + "\n"
}

/// Text on one line in which nothing is Markdown.
pub fn one_line(text: &str) -> String {
    let mut out = String::new();
    write_text(text, &mut out);
    guard(out.trim())
}

/// Only addresses of the web and of mail, written so that they cannot end early.
pub fn address(url: &str) -> Option<String> {
    let url = url.trim();
    let good = ["http://", "https://", "mailto:"].iter().any(|scheme| {
        url.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    });
    if !good || url.len() > LONGEST_ADDRESS {
        return None;
    }
    let mut out = String::with_capacity(url.len());
    for letter in url.chars() {
        let odd = letter.is_whitespace()
            || letter.is_control()
            || r#"()<>[]\"'`|*"#.contains(letter)
            || matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        if odd {
            let mut bytes = [0; 4];
            for byte in letter.encode_utf8(&mut bytes).bytes() {
                out += &format!("%{byte:02X}");
            }
        } else {
            out.push(letter);
        }
    }
    Some(out)
}

fn is_block(node: &Node) -> bool {
    matches!(
        node.tag(),
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "center"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "html"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "ul"
    ) || node.attribute("block").is_some()
}

fn holds_blocks(node: &Node) -> bool {
    node.children()
        .iter()
        .any(|child| is_block(child) || holds_blocks(child))
}

// Blocks

/// Adds one string for each block. Text between blocks is a paragraph.
fn blocks(nodes: &[Node], place: Place, out: &mut Vec<String>) {
    let mut run = String::new();
    for node in nodes {
        // A link around a whole card becomes one line with the words of the card.
        let opens = is_block(node) || (node.tag() != "a" && holds_blocks(node));
        if opens {
            finish(&mut run, out);
            block(node, place, out);
        } else {
            inline(node, place, &mut run);
        }
    }
    finish(&mut run, out);
}

fn finish(run: &mut String, out: &mut Vec<String>) {
    let text = std::mem::take(run);
    let text = tidy_breaks(&text);
    if !text.is_empty() {
        out.push(guard(&text));
    }
}

/// Without breaks at the ends.
fn tidy_breaks(text: &str) -> String {
    let lines = text.split("  \n").map(str::trim);
    let lines: Vec<&str> = lines.collect();
    let first = lines.iter().position(|line| !line.is_empty());
    let last = lines.iter().rposition(|line| !line.is_empty());
    match (first, last) {
        (Some(first), Some(last)) => lines[first..=last].join("  \n"),
        _ => String::new(),
    }
}

/// A paragraph must not begin like a heading, list or line.
fn guard(text: &str) -> String {
    let lines = text.split('\n').map(|line| {
        let mut letters = line.chars();
        match letters.next() {
            Some('#' | '+' | '-' | '=' | '~') => format!("\\{line}"),
            Some(first) if first.is_ascii_digit() => {
                let digits = line.bytes().take_while(u8::is_ascii_digit).count();
                if line[digits..].starts_with(['.', ')']) {
                    format!("{}\\{}", &line[..digits], &line[digits..])
                } else {
                    line.to_owned()
                }
            }
            _ => line.to_owned(),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn block(node: &Node, place: Place, out: &mut Vec<String>) {
    let deeper = Place {
        nested: place.nested + 1,
        ..place
    };
    let flat = place.nested >= NESTED;
    match node.tag() {
        // The writer is also used on a whole page, if there was no article.
        "nav" | "footer" | "form" | "aside" if is_around(node) => {}
        tag @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
            let line = Place {
                line: true,
                bold: true,
                ..place
            };
            let text = line_of(node.children(), line);
            if !text.is_empty() {
                let level = usize::from(tag.as_bytes()[1] - b'0');
                out.push(format!("{} {text}", "#".repeat(level)));
            }
        }
        "hr" => out.push("---".into()),
        "pre" => out.push(code_block(node)),
        "ul" | "ol" if !flat => list(node, deeper, out),
        "blockquote" if !flat => {
            let mut inside = Vec::new();
            blocks(node.children(), deeper, &mut inside);
            if !inside.is_empty() {
                out.push(prefixed(&inside.join("\n\n"), "> ", "> "));
            }
        }
        "table" => table(node, place, out),
        "dt" => {
            let text = line_of(
                node.children(),
                Place {
                    bold: true,
                    ..place
                },
            );
            if !text.is_empty() {
                out.push(format!("**{text}**"));
            }
        }
        _ => {
            if !is_around(node) {
                blocks(node.children(), place, out);
            }
        }
    }
}

/// All of it as one line, whatever it holds.
fn line_of(nodes: &[Node], place: Place) -> String {
    let place = Place {
        line: true,
        ..place
    };
    let mut out = String::new();
    for node in nodes {
        flatten(node, place, &mut out);
    }
    out.trim().to_owned()
}

/// Blocks that must fit into a line are set apart by a space, or by a break in a cell.
fn flatten(node: &Node, place: Place, out: &mut String) {
    let opens = is_block(node) || (node.tag() != "a" && holds_blocks(node));
    if !opens {
        inline(node, place, out);
        return;
    }
    let apart = if place.cell { "<br>" } else { " " };
    let gap = |out: &mut String| {
        let trimmed = out.trim_end().len();
        out.truncate(trimmed);
        if !out.is_empty() && !out.ends_with("<br>") {
            out.push_str(apart);
        }
    };
    gap(out);
    if node.tag() == "pre" {
        write_code(&node.text(), place, out);
    } else {
        for child in node.children() {
            flatten(child, place, out);
        }
    }
    gap(out);
    // Nothing follows the last one.
    if place.cell && node.children().is_empty() {
        while out.ends_with("<br>") {
            out.truncate(out.len() - 4);
        }
    }
}

fn prefixed(text: &str, first: &str, rest: &str) -> String {
    let lines = text.split('\n').enumerate().map(|(index, line)| {
        let prefix = if index == 0 { first } else { rest };
        if line.is_empty() {
            prefix.trim_end().to_owned()
        } else {
            format!("{prefix}{line}")
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn list(node: &Node, place: Place, out: &mut Vec<String>) {
    let ordered = node.tag() == "ol";
    let start = node.attribute("start").and_then(|start| start.parse().ok());
    let mut number: u32 = start.filter(|&start| start < 1_000_000).unwrap_or(1);
    let mut items = Vec::new();
    let mut loose = false;
    for child in node.children() {
        let mut inside = Vec::new();
        if child.tag() == "li" {
            blocks(child.children(), place, &mut inside);
        } else {
            blocks(std::slice::from_ref(child), place, &mut inside);
        }
        if inside.is_empty() {
            continue;
        }
        let is_list = |text: &String| {
            let start = text.trim_start_matches(|letter: char| letter.is_ascii_digit());
            text.starts_with("- ") || (start.len() < text.len() && start.starts_with(". "))
        };
        // Words and a list below them can stand close together.
        let close = inside.len() == 1 || (inside.len() == 2 && is_list(&inside[1]));
        loose |= !close;
        let mark = if ordered {
            format!("{number}. ")
        } else {
            "- ".into()
        };
        number += 1;
        let text = inside.join(if close { "\n" } else { "\n\n" });
        items.push(prefixed(&text, &mark, &" ".repeat(mark.len())));
    }
    if !items.is_empty() {
        out.push(items.join(if loose { "\n\n" } else { "\n" }));
    }
}

/// More backticks than any in it.
fn fence(text: &str, least: usize) -> String {
    let longest = text.split(|letter| letter != '`').map(str::len).max();
    "`".repeat(least.max(longest.unwrap_or(0) + 1))
}

fn code_block(node: &Node) -> String {
    let text = node.text();
    let text = text.trim_matches('\n').trim_end();
    let fence = fence(text, 3);
    let mut language = std::iter::once(node)
        .chain(node.children())
        .filter_map(|node| {
            let mut names = node.attribute("class")?.split_whitespace();
            let name = names.find_map(|name| {
                name.strip_prefix("language-")
                    .or_else(|| name.strip_prefix("lang-"))
            })?;
            let plain = |letter: char| letter.is_ascii_alphanumeric() || "+#-".contains(letter);
            (name.len() <= 20 && name.chars().all(plain)).then(|| name.to_owned())
        });
    let language = language.next().unwrap_or_default();
    format!("{fence}{language}\n{text}\n{fence}")
}

// Tables

fn rows<'a>(node: &'a Node, head: bool, out: &mut Vec<(bool, &'a Node)>) {
    for child in node.children() {
        match child.tag() {
            "tr" => out.push((head, child)),
            "thead" => rows(child, true, out),
            "tbody" | "tfoot" => rows(child, false, out),
            _ => {}
        }
    }
}

fn is_cell(node: &Node) -> bool {
    matches!(node.tag(), "td" | "th")
}

fn holds_table(node: &Node) -> bool {
    node.children()
        .iter()
        .any(|child| child.tag() == "table" || holds_table(child))
}

fn table(node: &Node, place: Place, out: &mut Vec<String>) {
    let mut lines = Vec::new();
    rows(node, false, &mut lines);
    lines.truncate(ROWS);
    let widest = lines.iter().map(|(_, row)| {
        let cells = row.children().iter().filter(|cell| is_cell(cell));
        cells.count()
    });
    let layout = matches!(node.attribute("role"), Some("presentation" | "none"))
        || widest.max().unwrap_or(0) < 2
        || holds_table(node)
        // A cell of a table cannot hold a table.
        || place.line;
    if layout {
        for (_, row) in lines {
            for cell in row.children() {
                blocks(cell.children(), place, out);
            }
        }
        return;
    }
    let captions = node.children().iter().filter(|it| it.tag() == "caption");
    for caption in captions {
        let text = line_of(
            caption.children(),
            Place {
                bold: true,
                ..place
            },
        );
        if !text.is_empty() {
            out.push(format!("**{text}**"));
        }
    }

    let count = lines.len();
    let mut grid: Vec<Vec<Option<String>>> = vec![Vec::new(); count];
    for (y, (_, row)) in lines.iter().enumerate() {
        let mut x = 0;
        for cell in row.children().iter().filter(|cell| is_cell(cell)) {
            while grid[y].get(x).is_some_and(Option::is_some) {
                x += 1;
            }
            let span = |name| {
                let span = cell.attribute(name).and_then(|span| span.parse().ok());
                span.unwrap_or(1_usize)
            };
            let wide = span("colspan").clamp(1, COLUMNS);
            // Zero means: down to the last row.
            let high = match span("rowspan") {
                0 => count - y,
                high => high.min(count - y),
            };
            if x + wide > COLUMNS {
                break;
            }
            let place = Place {
                cell: true,
                ..place
            };
            let mut text = Some(line_of(cell.children(), place));
            for line in &mut grid[y..y + high] {
                if line.len() < x + wide {
                    line.resize(x + wide, None);
                }
                for place in &mut line[x..x + wide] {
                    // The text stands in the first cell that it covers.
                    place.get_or_insert(text.take().unwrap_or_default());
                }
            }
            x += wide;
        }
    }
    let width = grid.iter().map(Vec::len).max().unwrap_or(0);
    let line = |cells: &[Option<String>]| {
        let cells = (0..width).map(|at| {
            let text = cells.get(at).and_then(Option::as_deref).unwrap_or_default();
            // A break at the end of a cell is nothing.
            text.trim_end_matches("<br>").trim().to_owned()
        });
        format!("| {} |", cells.collect::<Vec<_>>().join(" | "))
    };
    let named = lines.first().is_some_and(|(head, row)| {
        let mut cells = row.children().iter().filter(|cell| is_cell(cell));
        *head || cells.all(|cell| cell.tag() == "th")
    });
    let mut text = Vec::new();
    let body = if named {
        text.push(line(&grid[0]));
        &grid[1..]
    } else {
        // Markdown has no table without a first line of names.
        text.push(line(&[]));
        &grid[..]
    };
    text.push(format!("|{}", " --- |".repeat(width)));
    text.extend(body.iter().map(|cells| line(cells)));
    out.push(text.join("\n"));
}

// Text

fn write_text(text: &str, out: &mut String) {
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        // A no-break space is wanted, but looks like any other one here.
        if letter.is_whitespace() {
            if !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
            continue;
        }
        let word = |letter: Option<char>| letter.is_some_and(char::is_alphanumeric);
        let special = match letter {
            '\\' | '`' | '*' | '[' | ']' | '<' | '>' | '|' | '~' | '&' => true,
            // In the middle of a word it is only a letter.
            '_' => !(word(out.chars().next_back()) && word(letters.peek().copied())),
            _ => false,
        };
        if special {
            out.push('\\');
        }
        if !letter.is_control() {
            out.push(letter);
        }
    }
}

fn write_code(text: &str, place: Place, out: &mut String) {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return;
    }
    let fence = fence(&text, 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    // GitHub reads the bars of a table before anything else.
    let text = if place.cell {
        text.replace('|', "\\|")
    } else {
        text
    };
    out.push_str(&format!("{fence}{pad}{text}{pad}{fence}"));
}

/// Puts `mark` around what `write` adds, and its spaces outside.
fn marked(mark: &str, out: &mut String, write: impl FnOnce(&mut String)) {
    let mut inside = String::new();
    write(&mut inside);
    let text = inside.trim();
    if text.is_empty() {
        write_text(&inside, out);
        return;
    }
    let (starts, ends) = (
        inside.starts_with([' ', '\n']),
        inside.ends_with([' ', '\n']),
    );
    if starts && !out.is_empty() && !out.ends_with([' ', '\n']) {
        out.push(' ');
    }
    if out.ends_with(mark) && !out.ends_with(&format!("\\{mark}")) && !starts {
        // Two in a row are one.
        out.truncate(out.len() - mark.len());
    } else {
        out.push_str(mark);
    }
    out.push_str(text);
    out.push_str(mark);
    if ends {
        out.push(' ');
    }
}

fn inline(node: &Node, place: Place, out: &mut String) {
    let Node::Element { tag, children, .. } = node else {
        if let Node::Text(text) = node {
            // Leading space is kept only between words.
            if out.is_empty() && text.starts_with(char::is_whitespace) {
                out.push(' ');
                write_text(text.trim_start(), out);
            } else {
                write_text(text, out);
            }
        }
        return;
    };
    let all = |place: Place, out: &mut String| {
        for child in children {
            inline(child, place, out);
        }
    };
    match tag.as_str() {
        "br" if place.cell => out.push_str("<br>"),
        "br" if place.line => out.push(' '),
        "br" => out.push_str("  \n"),
        "b" | "strong" if !place.bold => {
            marked("**", out, |out| {
                all(
                    Place {
                        bold: true,
                        ..place
                    },
                    out,
                )
            });
        }
        "i" | "em" | "cite" | "dfn" if !place.italic => {
            marked("*", out, |out| {
                all(
                    Place {
                        italic: true,
                        ..place
                    },
                    out,
                )
            });
        }
        "s" | "del" | "strike" => marked("~~", out, |out| all(place, out)),
        "code" | "kbd" | "samp" | "tt" => write_code(&node.text(), place, out),
        "math" => {
            let formula = node.attribute("alttext").map(str::to_owned);
            write_code(&formula.unwrap_or_else(|| node.text()), place, out);
        }
        "sup" | "sub" if !place.link && node.children().iter().all(|it| it.tag().is_empty()) => {
            let mut text = String::new();
            all(place, &mut text);
            let text = text.trim();
            if !text.is_empty() {
                out.push_str(&format!("<{tag}>{text}</{tag}>"));
            }
        }
        "img" => image(node, place, out),
        "a" => link(node, place, out),
        _ => all(place, out),
    }
}

/// Text is wanted, so a picture is only told in words. One without words says nothing.
fn image(node: &Node, place: Place, out: &mut String) {
    let Some(url) = node.attribute("src").and_then(address) else {
        return;
    };
    let mut words = String::new();
    write_text(node.attribute("alt").unwrap_or_default(), &mut words);
    let words = words.trim();
    if words.is_empty() || is_badge(&url) {
        return;
    }
    out.push_str(&match place.link {
        true => words.to_owned(),
        false => format!("(Picture: {words})"),
    });
}

/// The little signs of code pages: "build passing", "42 stars".
fn is_badge(url: &str) -> bool {
    let url = url.to_ascii_lowercase();
    url.contains("badge") || url.contains("//img.shields.io/")
}

fn link(node: &Node, place: Place, out: &mut String) {
    let inside = Place {
        link: true,
        line: true,
        ..place
    };
    let mut text = String::new();
    for child in node.children() {
        flatten(child, inside, &mut text);
    }
    let url = node.attribute("href").and_then(address);
    let words = text.trim().trim_end_matches("<br>").to_owned();
    if words.is_empty() {
        return;
    }
    let space = |out: &mut String, is: bool| {
        if is && !out.is_empty() && !out.ends_with([' ', '\n']) {
            out.push(' ');
        }
    };
    space(out, text.starts_with(' '));
    match url {
        Some(url) if !place.link => {
            if node.text().trim() == url {
                out.push_str(&format!("<{url}>"));
            } else {
                out.push_str(&format!("[{words}]({url})"));
            }
        }
        _ => out.push_str(&words),
    }
    space(out, text.ends_with(' '));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::read;

    fn written(json: &str) -> String {
        markdown(&read(json).unwrap())
    }

    #[track_caller]
    fn check(json: &str, wanted: &str) {
        let body = format!(r#"["body",{{}},{json}]"#);
        assert_eq!(written(&body).trim_end(), wanted);
    }

    #[test]
    fn words_and_marks() {
        check(
            r#"["p",{},"a  ",["b",{},"bold "],"b ",["em",{},"it"],["code",{},"x`y"],"\n end"]"#,
            "a **bold** b *it*``x`y`` end",
        );
        check(r#"["p",{},["b",{},"a"],["b",{},"b"]]"#, "**ab**");
        check(r#"["p",{},["b",{},"a",["strong",{},"b"]]]"#, "**ab**");
        check(r#"["p",{},"one",["br",{}],"two",["br",{}]]"#, "one  \ntwo");
        check(r#"["h2",{},"A ",["b",{},"title"]]"#, "## A title");
        check(r#"["p",{},"x",["sup",{},"2"]]"#, "x<sup>2</sup>");
        check(
            r#"["div",{},"one",["p",{},"two"],"three"]"#,
            "one\n\ntwo\n\nthree",
        );
    }

    #[test]
    fn text_never_becomes_markdown_or_html() {
        check(
            r##"["p",{},"# no *no* _no_ <script>x</script> [a](b) &amp; snake_case ![i](j) a|b"]"##,
            r"\# no \*no\* \_no\_ \<script\>x\</script\> \[a\](b) \&amp; snake_case !\[i\](j) a\|b",
        );
        for (text, safe) in [
            ("1. x", r"1\. x"),
            ("- x", r"\- x"),
            ("--- ", r"\---"),
            ("===", r"\==="),
            ("> x", r"\> x"),
            ("```", r"\`\`\`"),
            ("2026 was", "2026 was"),
        ] {
            check(&format!(r#"["p",{{}},"{text}"]"#), safe);
        }
        // After a break as well.
        check(r##"["p",{},"a",["br",{}],"# b"]"##, "a  \n\\# b");
    }

    #[test]
    fn only_web_addresses_become_links() {
        check(
            r#"["p",{},["a",{"href":"https://a.example/x (1)"},"a"]," ",["a",{"href":"javascript:alert(1)"},"b"]]"#,
            "[a](https://a.example/x%20%281%29) b",
        );
        for bad in [
            "javascript:x",
            "data:text/html,x",
            "file:///c:/x",
            "/relative",
            "",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
        assert_eq!(
            address("https://a/\u{202e}x>").unwrap(),
            "https://a/%E2%80%AEx%3E"
        );
        check(
            r#"["p",{},["img",{"src":"https://a.example/i.png","alt":"a ] b"}],["img",{"src":"data:x"}]]"#,
            r"(Picture: a \] b)",
        );
        // A picture is a link by its words. A badge is none, and what has no words is nothing.
        check(
            r#"["p",{},["a",{"href":"https://a.example/"},["img",{"src":"https://a.example/i.png","alt":"Home"}]]]"#,
            "[Home](https://a.example/)",
        );
        check(
            r#"["p",{},"Fast. ",["a",{"href":"https://ci.example/"},["img",{"src":"https://img.shields.io/x.svg","alt":"build passing"}]],["img",{"src":"https://ci.example/badge.svg","alt":"42 stars"}],["img",{"src":"https://a.example/line.png","alt":""}]]"#,
            "Fast.",
        );
        // A whole card in a link.
        check(
            r#"["a",{"href":"https://a.example/"},["div",{},["h3",{},"Title"],["p",{},"More"]]]"#,
            "[Title More](https://a.example/)",
        );
        check(
            r#"["a",{"href":"https://a.example/"},"https://a.example/"]"#,
            "<https://a.example/>",
        );
    }

    #[test]
    fn lists_and_quotes_nest() {
        check(
            r#"["ul",{},["li",{},"a",["ol",{"start":"9"},["li",{},"b"],["li",{},"c"]]],["li",{},"d"]]"#,
            "- a\n  9. b\n  10. c\n- d",
        );
        check(
            r#"["ul",{},["li",{},["p",{},"a"],["p",{},"b"]],["li",{},"c"]]"#,
            "- a\n\n  b\n\n- c",
        );
        check(
            r#"["blockquote",{},["p",{},"a"],["blockquote",{},"b"]]"#,
            "> a\n>\n> > b",
        );
    }

    #[test]
    fn code_keeps_its_lines_and_cannot_escape() {
        check(
            r#"["pre",{},["code",{"class":"hljs language-rust"},"fn a() {\n    b\n}\n"]]"#,
            "```rust\nfn a() {\n    b\n}\n```",
        );
        check(r#"["pre",{},"a\n```\nb"]"#, "````\na\n```\nb\n````");
        check(r#"["pre",{"class":"language-a`b"},"x"]"#, "```\nx\n```");
    }

    #[test]
    fn tables_are_always_whole() {
        check(
            r#"["table",{},["caption",{},"Names"],["thead",{},["tr",{},["th",{},"A"],["th",{},"B|C"]]],
            ["tbody",{},["tr",{},["td",{},"1"],["td",{},["p",{},"x"],["p",{},"y"]]],["tr",{},["td",{},["code",{},"a|b"]]]]]"#,
            "**Names**\n\n| A | B\\|C |\n| --- | --- |\n| 1 | x<br>y |\n| `a\\|b` |  |",
        );
        // Without names, and with cells over several places.
        check(
            r#"["table",{},["tr",{},["td",{"rowspan":"2"},"a"],["td",{"colspan":"2"},"b"]],["tr",{},["td",{},"c"],["td",{},"d"]]]"#,
            "|  |  |  |\n| --- | --- | --- |\n| a | b |  |\n|  | c | d |",
        );
        // Spans that are far too large.
        let all = written(
            r#"["table",{},["tr",{},["td",{"rowspan":"99999999999"},"a"],["td",{"colspan":"4000"},"b"],["td",{"rowspan":"0"},"c"]],["tr",{},["td",{},"d"]]]"#,
        );
        let bars = |line: &str| line.matches('|').count();
        let mut lines = all.trim().lines();
        let first = lines.next().map(bars);
        assert!(lines.all(|line| Some(bars(line)) == first), "{all}");
        // Only a way to place things.
        check(
            r#"["table",{"role":"presentation"},["tr",{},["td",{},"a"],["td",{},"b"]]]"#,
            "a\n\nb",
        );
    }

    #[test]
    fn deep_and_strange_trees_end() {
        for tag in [
            "ul",
            "li",
            "blockquote",
            "b",
            "a",
            "table",
            "td",
            "tr",
            "div",
            "h1",
        ] {
            let deep = format!(
                "{}\"x\"{}",
                format!(r#"["{tag}",{{}},"#).repeat(100),
                "]".repeat(100)
            );
            written(&deep);
        }
    }
}
