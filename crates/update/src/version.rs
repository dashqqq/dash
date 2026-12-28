//! Versions as dash names them: 0.1.0-beta.2 comes before 0.1.0.

use std::{cmp::Ordering, fmt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    numbers: [u32; 3],
    beta: Option<u32>,
}

impl Version {
    /// Nothing for any other form.
    pub fn parse(text: &str) -> Option<Self> {
        let (numbers, beta) = match text.split_once("-beta.") {
            Some((numbers, beta)) => (numbers, Some(number(beta)?)),
            None => (text, None),
        };
        let mut parts = numbers.split('.').map(number);
        let numbers = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self { numbers, beta })
    }
}

/// Digits only: `parse` alone would also take a plus sign.
fn number(text: &str) -> Option<u32> {
    let is_plain = !text.is_empty() && text.bytes().all(|it| it.is_ascii_digit());
    is_plain.then(|| text.parse().ok()).flatten()
}

impl fmt::Display for Version {
    fn fmt(&self, to: &mut fmt::Formatter) -> fmt::Result {
        let [major, minor, patch] = self.numbers;
        write!(to, "{major}.{minor}.{patch}")?;
        match self.beta {
            Some(beta) => write!(to, "-beta.{beta}"),
            None => Ok(()),
        }
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let beta = |it: &Self| it.beta.unwrap_or(u32::MAX);
        (self.numbers, beta(self)).cmp(&(other.numbers, beta(other)))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_have_an_order() {
        let all = [
            "0.1.0-beta.1",
            "0.1.0-beta.2",
            "0.1.0-beta.10",
            "0.1.0",
            "0.1.1-beta.1",
            "0.10.0",
            "1.0.0",
        ];
        let read: Vec<_> = all.iter().map(|it| Version::parse(it).unwrap()).collect();
        assert!(read.is_sorted_by(|a, b| a < b));
        let shown: Vec<_> = read.iter().map(Version::to_string).collect();
        assert_eq!(shown, all);
    }

    #[test]
    fn anything_else_is_no_version() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1.2.3-rc.1",
            "+1.2.3",
            "1.2.3-beta.",
            "1.2.3/..",
            "1.2.3 ",
        ] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
    }
}
