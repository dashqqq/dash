//! Compares a file with the checksum that a site gives for it.

use std::{
    io::Read,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use sha2::{Digest, Sha256, Sha512};

/// One file that is or was read. It ends when `stop` is set.
#[derive(Clone, Debug, Default)]
pub struct Check {
    pub stop: Arc<AtomicBool>,
    /// Bytes.
    pub read: Arc<AtomicU64>,
    /// `None` while it is read.
    pub result: Option<Outcome>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing to compare with, so only the checksum itself.
    Alone(String),
    Same,
    Different,
    Unreadable,
}

impl Outcome {
    /// For tests.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Alone(_) => "alone",
            Self::Same => "same",
            Self::Different => "different",
            Self::Unreadable => "unreadable",
        }
    }
}

/// The checksum in a text that the user copied, such as "SHA256: 9f86…" or a line of a list.
/// Only the two kinds that nobody can forge.
pub fn wanted(text: &str) -> Option<String> {
    let mut words = text
        .get(..text.len().min(4000))
        .unwrap_or_default()
        .split(|letter: char| !letter.is_ascii_alphanumeric());
    let found = words.find(|word| {
        matches!(word.len(), 64 | 128) && word.bytes().all(|it| it.is_ascii_hexdigit())
    });
    found.map(str::to_ascii_lowercase)
}

/// Reads the whole file. Takes a while for a large one, so not on the UI thread.
pub fn compare(path: &Path, wanted: Option<&str>, check: &Check) -> Option<Outcome> {
    let long = wanted.is_some_and(|wanted| wanted.len() == 128);
    let sum = if long {
        sum::<Sha512>(path, check)
    } else {
        sum::<Sha256>(path, check)
    };
    if check.stop.load(Ordering::Relaxed) {
        return None;
    }
    Some(match (sum, wanted) {
        (Err(_), _) => Outcome::Unreadable,
        (Ok(sum), None) => Outcome::Alone(sum),
        (Ok(sum), Some(wanted)) if sum == wanted => Outcome::Same,
        (Ok(_), Some(_)) => Outcome::Different,
    })
}

fn sum<D: Digest>(path: &Path, check: &Check) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let (mut digest, mut buffer) = (D::new(), vec![0; 1 << 20]);
    while !check.stop.load(Ordering::Relaxed) {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
        check.read.fetch_add(count as u64, Ordering::Relaxed);
    }
    let sum = digest.finalize();
    Ok(sum.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Of "abc", from the standard.
    const SHORT: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const LONG: &str = "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
                        2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f";

    #[test]
    fn a_copied_checksum_is_found_in_its_line() {
        let upper = SHORT.to_uppercase();
        for text in [
            SHORT.to_owned(),
            format!("SHA256: {upper}\n"),
            format!("{SHORT} *setup.zip"),
        ] {
            assert_eq!(wanted(&text).as_deref(), Some(SHORT), "{text}");
        }
        assert_eq!(wanted("d41d8cd98f00b204e9800998ecf8427e"), None);
        assert_eq!(wanted("nothing"), None);
        // A letter of more than one byte where the text is cut.
        assert_eq!(wanted(&"ä".repeat(3999)), None);
    }

    #[test]
    fn a_file_is_compared_with_it() {
        let zeros = "0".repeat(64);
        let path = std::env::temp_dir().join(format!("dash-checksum-{}", std::process::id()));
        std::fs::write(&path, "abc").unwrap();
        let compare = |wanted| compare(&path, wanted, &Check::default());
        assert_eq!(compare(None), Some(Outcome::Alone(SHORT.into())));
        assert_eq!(compare(Some(SHORT)), Some(Outcome::Same));
        assert_eq!(compare(Some(LONG)), Some(Outcome::Same));
        assert_eq!(compare(Some(&zeros)), Some(Outcome::Different));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(compare(None), Some(Outcome::Unreadable));
    }
}
