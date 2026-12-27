//! Passwords that the user brought to dash in the export file of another browser.
//!
//! They lie in one file, encrypted by Windows for this user. dash opens it only after Windows
//! Hello, for one login at a time, and fills it only after a click and only on exactly the site
//! that it belongs to. What this protects from, and what not, is in
//! `docs/VAULT.md`.

mod csv;
mod windows_api;

use std::{fmt, path::Path};

use anyhow::{Context, Result, ensure};
pub use windows_api::{Hello, ask_hello, can_ask_hello};

/// More is not an export file of a person.
pub const LARGEST: u64 = 32 << 20;
const MOST: usize = 20_000;

/// Text that is overwritten when it is no longer needed, and never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// Where this is called, a password is used.
    pub fn show(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("(secret)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        wipe(&mut bytes);
    }
}

/// Writes zeros that the compiler may not leave out.
pub fn wipe(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: A valid reference to a byte.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    /// "https://host" or "https://host:port", as a page says it itself.
    pub site: String,
    pub name: String,
    pub password: Secret,
}

/// What an export file held.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Export {
    pub logins: Vec<Login>,
    /// Lines for apps, for sites without encryption, and without a password.
    pub skipped: usize,
}

/// Which vault a file is. One made by a test can be opened without Windows Hello, and so
/// must never be mistaken for a real one, nor the other way around.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Real,
    Test,
}

impl Kind {
    /// Mixed into the encryption. It is not a secret.
    fn mark(self) -> &'static [u8] {
        match self {
            Self::Real => b"dash vault 1",
            Self::Test => b"dash vault for tests",
        }
    }
}

/// Whether this is the build for `bench vault`. A release has no way to turn it on.
pub const HTTP_FOR_TESTS: bool = cfg!(feature = "http-for-tests");

/// The site of an address, for comparing. `None` for everything but https.
pub fn site_of(url: &str, kind: Kind) -> Option<String> {
    // Tests have no server with a certificate. Only their kind of vault also takes pages of
    // this computer.
    let local = ["http://127.0.0.1:", "http://localhost:"];
    let scheme = match url.get(..8) {
        Some(start) if start.eq_ignore_ascii_case("https://") => "https://",
        _ if HTTP_FOR_TESTS && kind == Kind::Test && local.iter().any(|it| url.starts_with(it)) => {
            "http://"
        }
        _ => return None,
    };
    let authority = url[scheme.len()..].split(['/', '?', '#', '\\']).next()?;
    // A name before the host, or a character that a real one cannot have, is a trick or a
    // mistake.
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']');
    if authority.is_empty() || !authority.chars().all(plain) {
        return None;
    }
    let host = authority.to_ascii_lowercase();
    let host = host.strip_suffix(":443").unwrap_or(&host);
    (!host.is_empty() && !host.starts_with(':')).then(|| format!("{scheme}{host}"))
}

/// Reads the CSV file that a browser writes when the user exports passwords.
pub fn read_export(text: &str, kind: Kind) -> Result<Export> {
    let mut rows = csv::rows(text);
    let head = rows.next().context("the file is empty")?;
    let find = |names: &[&str]| {
        head.iter()
            .position(|it| names.contains(&it.trim().to_ascii_lowercase().as_str()))
    };
    // Chrome, Edge, Brave, Opera and Vivaldi, then Firefox.
    let url = find(&["url", "origin"]);
    let name = find(&["username", "login"]);
    let password = find(&["password"]);
    let (Some(url), Some(name), Some(password)) = (url, name, password) else {
        anyhow::bail!("this is not a list of passwords");
    };
    let mut export = Export::default();
    for mut row in rows.take(MOST) {
        let site = row.get(url).and_then(|it| site_of(it.trim(), kind));
        let secret = row.get_mut(password).map(std::mem::take);
        let secret = Secret::new(secret.unwrap_or_default());
        let name = row.get(name).cloned().unwrap_or_default();
        match site {
            Some(site) if !secret.show().is_empty() => {
                let login = Login {
                    site,
                    name,
                    password: secret,
                };
                if !export.logins.contains(&login) {
                    export.logins.push(login);
                }
            }
            _ => export.skipped += 1,
        }
        // A note can be as secret as a password.
        row.into_iter().for_each(|it| drop(Secret(it)));
    }
    Ok(export)
}

/// Adds new ones. A login with the same site and name gets the new password.
pub fn merge(all: &mut Vec<Login>, new: Vec<Login>) {
    for login in new {
        let same = |it: &&mut Login| it.site == login.site && it.name == login.name;
        match all.iter_mut().find(same) {
            Some(known) => *known = login,
            None => all.push(login),
        }
    }
}

/// The logins for exactly the site of this page.
pub fn for_page<'a>(all: &'a [Login], url: &str, kind: Kind) -> Vec<&'a Login> {
    let Some(site) = site_of(url, kind) else {
        return Vec::new();
    };
    all.iter().filter(|login| login.site == site).collect()
}

/// How the decrypted file begins. The first version was JSON, which begins with a bracket. Its
/// reader left copies of passwords in memory.
const START: &[u8] = b"dash logins 2\n";

/// Every text with its length before it. The room is made at once, because growing would leave
/// the older, shorter copy in memory.
fn pack(logins: &[Login]) -> Result<Vec<u8>> {
    let texts = || {
        let each = |it: &'_ Login| [it.site.as_str(), &it.name, it.password.show()].map(str::len);
        logins.iter().flat_map(each)
    };
    let size = START.len() + texts().map(|length| length + 4).sum::<usize>();
    let mut plain = Vec::with_capacity(size);
    plain.extend_from_slice(START);
    for login in logins {
        for text in [login.site.as_str(), &login.name, login.password.show()] {
            plain.extend_from_slice(&u32::try_from(text.len())?.to_le_bytes());
            plain.extend_from_slice(text.as_bytes());
        }
    }
    debug_assert_eq!(plain.len(), size);
    Ok(plain)
}

fn unpack(plain: &[u8]) -> Result<Vec<Login>> {
    let Some(mut rest) = plain.strip_prefix(START) else {
        let list: Vec<[String; 3]> = serde_json::from_slice(plain)?;
        let login = |[site, name, password]: [String; 3]| Login {
            site,
            name,
            password: Secret(password),
        };
        return Ok(list.into_iter().map(login).collect());
    };
    let mut text = || -> Result<Option<String>> {
        let Some((length, after)) = rest.split_first_chunk() else {
            ensure!(rest.is_empty(), "the file ends too early");
            return Ok(None);
        };
        let length = u32::from_le_bytes(*length) as usize;
        let (text, after) = after
            .split_at_checked(length)
            .context("the file ends too early")?;
        rest = after;
        Ok(Some(std::str::from_utf8(text)?.to_owned()))
    };
    let mut logins = Vec::new();
    while let Some(site) = text()? {
        logins.push(Login {
            site,
            name: text()?.context("no name")?,
            password: Secret(text()?.context("no password")?),
        });
    }
    Ok(logins)
}

/// Writes the vault anew. What was there stays until the new file is whole.
pub fn save(path: &Path, logins: &[Login], kind: Kind) -> Result<()> {
    let mut plain = pack(logins)?;
    let sealed = windows_api::protect(&plain, kind.mark());
    wipe(&mut plain);
    let new = path.with_extension("new");
    std::fs::write(&new, sealed?)?;
    std::fs::rename(&new, path)?;
    Ok(())
}

pub fn load(path: &Path, kind: Kind) -> Result<Vec<Login>> {
    ensure!(std::fs::metadata(path)?.len() <= LARGEST * 2, "too large");
    let sealed = std::fs::read(path)?;
    let mut plain = windows_api::unprotect(&sealed, kind.mark())?;
    let logins = unpack(&plain);
    wipe(&mut plain);
    logins
}

/// For the fuzzer, see `fuzz/README.md`. Not in any normal build.
#[cfg(fuzzing)]
pub fn fuzz(data: &[u8]) {
    let _ = unpack(data);
    if let Ok(text) = std::str::from_utf8(data)
        && let Ok(export) = read_export(text, Kind::Real)
    {
        let packed = pack(&export.logins).expect("what was read can be kept");
        assert!(unpack(&packed).expect("what was kept can be read") == export.logins);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(site: &str, name: &str, password: &str) -> Login {
        Login {
            site: site.into(),
            name: name.into(),
            password: Secret::new(password),
        }
    }

    #[test]
    fn only_exactly_the_same_site_matches() {
        let all = [login("https://bank.example", "me", "x")];
        for (url, matches) in [
            ("https://bank.example/", true),
            ("https://bank.example:443/login?a=1", true),
            ("HTTPS://BANK.example/x", true),
            ("http://bank.example/", false),
            ("https://www.bank.example/", false),
            ("https://bank.example.evil.example/", false),
            ("https://evil.example/https://bank.example/", false),
            ("https://evil.example\\@bank.example/", false),
            ("https://bank.example@evil.example/", false),
            ("https://bank.example:8443/", false),
            ("https://bank.example./", false),
            ("https://bаnk.example/", false),
            ("https://xn--bnk-7cd.example/", false),
            ("data:text/html,https://bank.example/", false),
            ("https://", false),
            ("", false),
        ] {
            assert_eq!(
                !for_page(&all, url, Kind::Real).is_empty(),
                matches,
                "{url}"
            );
        }
        let local = "http://localhost:1/";
        assert_eq!(site_of(local, Kind::Real), None);
        let tests = HTTP_FOR_TESTS.then(|| "http://localhost:1".to_owned());
        assert_eq!(site_of(local, Kind::Test), tests);
        for url in [
            "http://localhost.evil.example:1/",
            "http://localhost:1@evil.example/",
        ] {
            assert_eq!(site_of(url, Kind::Test), None, "{url}");
        }
    }

    #[test]
    fn export_files_of_both_kinds_are_read() {
        let chrome = "name,url,username,password,note\r\n\
            a,https://a.example/login,me,\"p,\"\"1\"\"\nx\",\r\n\
            app,android://abc@com.app/,me,p2,\r\n\
            old,http://plain.example/,me,p3,\r\n\
            none,https://b.example/,me,,\r\n\
            a,https://a.example/other,me,\"p,\"\"1\"\"\nx\",\r\n";
        let export = read_export(chrome, Kind::Real).unwrap();
        assert_eq!(export.skipped, 3);
        assert_eq!(
            export.logins,
            [login("https://a.example", "me", "p,\"1\"\nx")]
        );
        let firefox = "\u{feff}\"url\",\"username\",\"password\",\"httpRealm\"\n\
            \"https://a.example:8443\",\"\",\"p\",\"\"\n";
        let export = read_export(firefox, Kind::Real).unwrap();
        assert_eq!(export.logins, [login("https://a.example:8443", "", "p")]);
        for bad in ["", "a,b,c\n1,2,3\n", "url,username\nhttps://a.example,me\n"] {
            assert!(read_export(bad, Kind::Real).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_file_shows_nothing_and_kinds_do_not_mix() {
        let folder = std::env::temp_dir().join(format!("dash-vault-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("vault");
        let logins = [login("https://a.example", "someone", "SECRET-WORD")];
        save(&file, &logins, Kind::Real).unwrap();
        let bytes = std::fs::read(&file).unwrap();
        for word in ["SECRET-WORD", "someone", "a.example"] {
            let there = bytes.windows(word.len()).any(|it| it == word.as_bytes());
            assert!(!there, "{word}");
        }
        assert_eq!(load(&file, Kind::Real).unwrap(), logins);
        assert!(load(&file, Kind::Test).is_err());
        let mut changed = bytes;
        let middle = changed.len() / 2;
        changed[middle] ^= 1;
        std::fs::write(&file, changed).unwrap();
        assert!(load(&file, Kind::Real).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_vault_of_the_first_version_still_opens() {
        let old = br#"[["https://a.example","me","p\"1\\"],["https://b.example","","\u00e9"]]"#;
        let logins = [
            login("https://a.example", "me", "p\"1\\"),
            login("https://b.example", "", "\u{e9}"),
        ];
        assert_eq!(unpack(old).unwrap(), logins);
        let new = pack(&logins).unwrap();
        assert_eq!(unpack(&new).unwrap(), logins);
        assert_eq!(unpack(&pack(&[]).unwrap()).unwrap(), []);
        // A damaged one is an error, never a shorter list.
        for end in START.len() + 1..new.len() {
            let whole_login = 14 + 4 + 17 + 4 + 2 + 4 + 4;
            assert_eq!(unpack(&new[..end]).is_ok(), end == whole_login, "{end}");
        }
    }

    #[test]
    fn passwords_are_never_printed() {
        let text = format!("{:?}", login("https://a.example", "me", "SECRET-WORD"));
        assert!(!text.contains("SECRET-WORD"));
    }

    #[test]
    fn a_newer_password_takes_the_place_of_the_old_one() {
        let mut all = vec![login("https://a.example", "me", "old")];
        merge(
            &mut all,
            vec![
                login("https://a.example", "me", "new"),
                login("https://a.example", "other", "p"),
            ],
        );
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].password.show(), "new");
    }
}
