//! Tables as text: commas between, quotes around what contains one.
//!
//! Any field may be a password, so no part of one stays behind in memory when it grows.

fn push(field: &mut String, letter: char) {
    if field.len() + letter.len_utf8() > field.capacity() {
        let mut longer = String::with_capacity((field.capacity() * 2).max(64));
        longer.push_str(field);
        drop(super::Secret(std::mem::replace(field, longer)));
    }
    field.push(letter);
}

/// The rows. Text that ends inside quotes gives what is there.
pub fn rows(text: &str) -> impl Iterator<Item = Vec<String>> + '_ {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut letters = text.chars().peekable();
    std::iter::from_fn(move || {
        while letters.next_if(|it| matches!(it, '\r' | '\n')).is_some() {}
        letters.peek()?;
        let mut row = vec![String::new()];
        let mut quoted = false;
        while let Some(letter) = letters.next() {
            let field = row.last_mut().expect("never empty");
            match letter {
                '"' if quoted => {
                    if letters.next_if_eq(&'"').is_some() {
                        push(field, '"');
                    } else {
                        quoted = false;
                    }
                }
                '"' if field.is_empty() => quoted = true,
                ',' if !quoted => row.push(String::new()),
                '\r' | '\n' if !quoted => break,
                _ => push(field, letter),
            }
        }
        Some(row)
    })
}

#[cfg(test)]
mod tests {
    use super::rows;

    #[test]
    fn quotes_commas_and_lines_are_kept_apart() {
        let read: Vec<_> = rows("a,\"b,\"\"c\"\"\n\",\r\n\n,x\"y,\n\"open").collect();
        assert_eq!(
            read,
            [
                vec!["a", "b,\"c\"\n", ""],
                vec!["", "x\"y", ""],
                vec!["open"],
            ]
        );
        assert_eq!(rows("").count(), 0);
    }
}
