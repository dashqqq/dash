//! The page as a tree. Reading it never goes deeper or further than the limits here.

use serde_json::Value;

/// serde_json itself refuses anything deeper than 128.
const DEEPEST: usize = 120;
const MOST: usize = 300_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Text(String),
    Element {
        /// In small letters.
        tag: String,
        attributes: Vec<(String, String)>,
        children: Vec<Node>,
    },
}

impl Node {
    pub fn tag(&self) -> &str {
        match self {
            Self::Text(_) => "",
            Self::Element { tag, .. } => tag,
        }
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        let Self::Element { attributes, .. } = self else {
            return None;
        };
        let mut all = attributes.iter();
        all.find(|(it, _)| it == name)
            .map(|(_, value)| value.as_str())
    }

    pub fn children(&self) -> &[Self] {
        match self {
            Self::Text(_) => &[],
            Self::Element { children, .. } => children,
        }
    }

    /// Letters in it that are not spaces.
    pub fn weight(&self) -> usize {
        match self {
            Self::Text(text) => text
                .chars()
                .filter(|letter| !letter.is_whitespace())
                .count(),
            Self::Element { children, .. } => children.iter().map(Self::weight).sum(),
        }
    }

    /// All text in it, as written.
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut String) {
        match self {
            Self::Text(text) => out.push_str(text),
            Self::Element { tag, .. } if tag == "br" => out.push('\n'),
            Self::Element { children, .. } => {
                for child in children {
                    child.collect(out);
                }
            }
        }
    }
}

/// `["p",{"class":"x"},"text",["b",{},"more"]]`
pub fn read(json: &str) -> Option<Node> {
    let value: Value = serde_json::from_str(json).ok()?;
    let mut left = MOST;
    let node = build(value, 0, &mut left)?;
    matches!(node, Node::Element { .. }).then_some(node)
}

fn build(value: Value, depth: usize, left: &mut usize) -> Option<Node> {
    *left = left.checked_sub(1)?;
    match value {
        Value::String(text) => Some(Node::Text(text)),
        Value::Array(parts) if depth < DEEPEST => {
            let mut parts = parts.into_iter();
            let Some(Value::String(tag)) = parts.next() else {
                return None;
            };
            let Some(Value::Object(attributes)) = parts.next() else {
                return None;
            };
            let attributes = attributes
                .into_iter()
                .filter_map(|(name, value)| match value {
                    Value::String(value) => Some((name, value)),
                    _ => None,
                });
            let attributes = attributes.collect();
            // One odd child is left out, not the page.
            let children = parts.filter_map(|part| build(part, depth + 1, left));
            Some(Node::Element {
                tag: tag.to_ascii_lowercase(),
                attributes,
                children: children.collect(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_trees_do_no_harm() {
        let node = read(r#"["DIV",{"a":"1","b":2},"x",7,null,["b",{},"y"],[1],["i"]]"#).unwrap();
        assert_eq!(node.tag(), "div");
        assert_eq!(
            (node.attribute("a"), node.attribute("b")),
            (Some("1"), None)
        );
        assert_eq!(node.text(), "xy");
        for depth in [100, 10_000] {
            let deep = format!("{}\"x\"{}", r#"["b",{},"#.repeat(depth), "]".repeat(depth));
            // It either reads or refuses.
            read(&deep);
        }
        let wide = format!(r#"["b",{{}}{}]"#, r#","x""#.repeat(MOST + 10));
        assert_eq!(read(&wide).unwrap().children().len(), MOST - 1);
    }
}
