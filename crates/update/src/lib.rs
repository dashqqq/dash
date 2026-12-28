//! What a new version of dash must prove, and where an update keeps its notes. No network, no
//! window and no registry in here: dash, its setup and the tests share this.

pub mod keys;
pub mod notes;
mod signature;
mod version;

#[cfg(feature = "sign")]
pub use signature::sign;
pub use signature::{Key, hash, is_signed};
pub use version::Version;

/// The list of releases. GitHub wants no key for it, and learns the address of the PC, as every
/// server does.
pub const RELEASES: &str = "https://api.github.com/repos/dashqqq/dash/releases?per_page=10";
/// Followed by the tag and the name of the file.
pub const FILES: &str = "https://github.com/dashqqq/dash/releases/download";
/// For people, when dash cannot do it itself.
pub const PAGE: &str = "https://github.com/dashqqq/dash/releases";

/// A setup is about 15 MB.
pub const LARGEST: usize = 200 << 20;
const FIRST_LINE: &str = "dash update 1";
const LINES: usize = 3;
const LONGEST_LINE: usize = 120;

/// What a signed note says about a version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct News {
    pub version: Version,
    pub size: usize,
    pub hash: [u8; 32],
    /// What is new, for the user.
    pub lines: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Nobody who may has signed this.
    Signature,
    /// It is signed, but not a note that this version of dash understands.
    Unreadable,
    /// Not newer than what is here, or older than what was offered before.
    Old,
    /// The setup is not the one that the note is about.
    Changed,
}

impl News {
    /// The text that gets signed.
    pub fn text(&self) -> String {
        let mut text = format!(
            "{FIRST_LINE}\nversion {}\nsetup {} {}\n",
            self.version,
            self.size,
            hex(&self.hash)
        );
        for line in &self.lines {
            text += &format!("new {line}\n");
        }
        text
    }

    /// Reads a note only after its signature is found good. The signature is the last line, and
    /// covers every byte before it.
    pub fn read(note: &[u8], keys: &[Key]) -> Result<Self, Refusal> {
        const MARK: &[u8] = b"signature ";
        let end = note.trim_ascii_end();
        let start = end
            .iter()
            .rposition(|&it| it == b'\n')
            .ok_or(Refusal::Signature)?
            + 1;
        let (text, last) = (&note[..start], &end[start..]);
        let signature = last
            .strip_prefix(MARK)
            .and_then(|it| std::str::from_utf8(it).ok())
            .and_then(unhex::<64>)
            .ok_or(Refusal::Signature)?;
        if !keys.iter().any(|key| is_signed(text, &signature, key)) {
            return Err(Refusal::Signature);
        }
        std::str::from_utf8(text)
            .ok()
            .and_then(Self::parse)
            .ok_or(Refusal::Unreadable)
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != FIRST_LINE {
            return None;
        }
        let version = Version::parse(lines.next()?.strip_prefix("version ")?)?;
        let (size, hash) = lines.next()?.strip_prefix("setup ")?.split_once(' ')?;
        let size = size.parse().ok().filter(|it| *it > 0 && *it <= LARGEST)?;
        let hash = unhex(hash)?;
        let lines: Option<Vec<String>> = lines
            .map(|line| line.strip_prefix("new ").map(shown))
            .collect();
        let mut lines = lines?;
        lines.truncate(LINES);
        Some(Self {
            version,
            size,
            hash,
            lines,
        })
    }

    /// `seen` is the newest version that was ever offered here. Nobody may offer an older one
    /// again, whose faults are known by now.
    pub fn is_newer(&self, own: &Version, seen: Option<&Version>) -> Result<(), Refusal> {
        let old = self.version <= *own || seen.is_some_and(|seen| self.version < *seen);
        if old { Err(Refusal::Old) } else { Ok(()) }
    }

    pub fn fits(&self, setup: &[u8]) -> Result<(), Refusal> {
        if setup.len() == self.size && hash(setup) == Some(self.hash) {
            Ok(())
        } else {
            Err(Refusal::Changed)
        }
    }
}

/// The setup that waits in `place`, if it still is what its signed note says. Nobody can change it
/// while the returned file is open.
pub fn waiting(place: &notes::Place, keys: &[Key]) -> Result<(News, std::fs::File), Refusal> {
    use std::{io::Read, os::windows::fs::OpenOptionsExt};
    const OTHERS_MAY_READ: u32 = 1;
    let note = std::fs::read(place.note()).map_err(|_| Refusal::Changed)?;
    let news = News::read(&note, keys)?;
    let mut options = std::fs::OpenOptions::new();
    let opened = options.read(true).share_mode(OTHERS_MAY_READ);
    let mut file = opened.open(place.setup()).map_err(|_| Refusal::Changed)?;
    let mut setup = Vec::new();
    // One byte more than it may have is enough to see that it is another one.
    let most = news.size as u64 + 1;
    (&mut file)
        .take(most)
        .read_to_end(&mut setup)
        .map_err(|_| Refusal::Changed)?;
    news.fits(&setup)?;
    Ok((news, file))
}

/// One line without anything that could change how it looks.
fn shown(line: &str) -> String {
    let good = |it: &char| {
        !it.is_control()
            && !matches!(it, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    line.chars().filter(good).take(LONGEST_LINE).collect()
}

pub fn note_name(version: &Version) -> String {
    format!("dash-{version}-update.txt")
}

pub fn setup_name(version: &Version) -> String {
    format!("dash-{version}-setup.exe")
}

/// The newest version in GitHub's list, with its tag. The list proves nothing: only the signed
/// note of that version does. A list that is no list has none.
pub fn newest(list: &str) -> Option<(String, Version)> {
    const NAME: &str = "\"tag_name\"";
    let tags = list.split(NAME).skip(1).filter_map(|rest| {
        let rest = rest.trim_start().strip_prefix(':')?.trim_start();
        let tag = rest.strip_prefix('"')?.split('"').next()?;
        // Everything that could lead an address elsewhere is no version.
        let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag))?;
        Some((tag.to_owned(), version))
    });
    tags.max_by(|a, b| a.1.cmp(&b.1))
}

pub fn hex(data: &[u8]) -> String {
    data.iter().map(|it| format!("{it:02x}")).collect()
}

pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.as_bytes();
    if text.len() != 2 * N || !text.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut data = [0; N];
    for (to, pair) in data.iter_mut().zip(text.chunks(2)) {
        *to = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn news(version: &str) -> News {
        News {
            version: Version::parse(version).unwrap(),
            size: 5,
            hash: hash(b"setup").unwrap(),
            lines: vec!["The sidebar can be narrow".into()],
        }
    }

    fn signed(text: &str, secret: &[u8; 96]) -> Vec<u8> {
        let signature = sign(text.as_bytes(), secret).unwrap();
        format!("{text}signature {}\n", hex(&signature)).into_bytes()
    }

    /// Made by `scripts/update-key.ps1` with a key that was thrown away.
    #[test]
    fn a_note_of_the_script_is_read() {
        let key = "5bd84d313aa139d0c8a0f7488d841a4b6e1f0aad3b28665c02fdf71a85180983\
                   fde22d7156f39e9d607f705f7c2452c5b650686112940a2c8360a120fcf3306c";
        let note = include_bytes!("../tests/from-the-script.txt");
        let news = News::read(note, &[unhex(key).unwrap()]).unwrap();
        assert_eq!(news.version, Version::parse("9.9.9").unwrap());
        assert_eq!(news.lines, ["One", "Two ä"]);
        let setup: Vec<u8> = (1..=50).collect();
        assert_eq!(news.fits(&setup), Ok(()));
        assert_eq!(news.fits(&setup[1..]), Err(Refusal::Changed));
    }

    #[test]
    fn only_a_signed_note_counts() {
        let (key, secret) = keys::make().unwrap();
        let (other, _) = keys::make().unwrap();
        let good = signed(&news("0.2.0").text(), &secret);
        assert_eq!(News::read(&good, &[other, key]), Ok(news("0.2.0")));
        assert_eq!(News::read(&good, &[other]), Err(Refusal::Signature));
        assert_eq!(News::read(&good, &[]), Err(Refusal::Signature));
        // Each single byte matters, whether in the text or in the signature.
        for at in 0..good.len() - 1 {
            let mut bad = good.clone();
            bad[at] ^= 1;
            assert!(News::read(&bad, &[key]).is_err(), "byte {at}");
        }
        let without = news("0.2.0").text().into_bytes();
        assert_eq!(News::read(&without, &[key]), Err(Refusal::Signature));
        // Nothing may be added in front, behind or between.
        for bad in [
            [b"x\n", &good[..]].concat(),
            [&good[..], b"new More\n"].concat(),
            [&good[..], &good[..]].concat(),
        ] {
            assert_eq!(News::read(&bad, &[key]), Err(Refusal::Signature));
        }
        assert_eq!(News::read(b"", &[key]), Err(Refusal::Signature));
    }

    #[test]
    fn a_signed_note_of_another_kind_is_not_understood() {
        let (key, secret) = keys::make().unwrap();
        for text in [
            "dash update 2\nversion 0.2.0\n".to_owned(),
            "dash update 1\nversion ../0.2.0\n".to_owned(),
            news("0.2.0").text().replace("setup 5", "setup 0"),
            news("0.2.0")
                .text()
                .replace("setup 5", "setup 999999999999"),
            news("0.2.0").text() + "run something\n",
        ] {
            let read = News::read(&signed(&text, &secret), &[key]);
            assert_eq!(read, Err(Refusal::Unreadable), "{text}");
        }
        let mut long = news("0.2.0");
        long.lines = vec![
            "a\u{202e}b\u{7}".into(),
            "x".repeat(500),
            "c".into(),
            "d".into(),
        ];
        let read = News::read(&signed(&long.text(), &secret), &[key]).unwrap();
        assert_eq!(read.lines[0], "ab");
        assert_eq!((read.lines.len(), read.lines[1].len()), (3, LONGEST_LINE));
    }

    #[test]
    fn older_ones_are_refused() {
        let version = |text| Version::parse(text).unwrap();
        let own = version("0.1.0-beta.2");
        assert_eq!(news("0.1.0-beta.3").is_newer(&own, None), Ok(()));
        for old in ["0.1.0-beta.2", "0.1.0-beta.1", "0.0.9"] {
            assert_eq!(news(old).is_newer(&own, None), Err(Refusal::Old));
        }
        let seen = version("0.1.0-beta.4");
        let offered = news("0.1.0-beta.3").is_newer(&own, Some(&seen));
        assert_eq!(offered, Err(Refusal::Old));
        assert_eq!(news("0.1.0-beta.4").is_newer(&own, Some(&seen)), Ok(()));
    }

    #[test]
    fn a_changed_setup_is_refused() {
        assert_eq!(news("0.2.0").fits(b"setup"), Ok(()));
        assert_eq!(news("0.2.0").fits(b"setuq"), Err(Refusal::Changed));
        assert_eq!(news("0.2.0").fits(b"setup "), Err(Refusal::Changed));
    }

    #[test]
    fn the_newest_release_is_found_whatever_else_is_in_the_list() {
        let list = r#"[{"tag_name": "v0.1.0-beta.9","x":1},{"tag_name":"v0.1.0-beta.10"},
            {"tag_name":"v9/../../evil"},{"tag_name":"nightly"},{"tag_name":7}]"#;
        let found = newest(list).unwrap();
        assert_eq!(found.0, "v0.1.0-beta.10");
        assert_eq!(newest("<html>not found</html>"), None);
        assert_eq!(newest("[]"), None);
    }
}
