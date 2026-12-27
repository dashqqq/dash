//! How the bridge finds the window: a small file with the name of the pipe and the secret. It
//! lies in a folder of this user and is gone when the window is.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};

/// Neither the secret nor the name of the pipe may end up in a log, so this has no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    pub(crate) pipe: String,
    pub(crate) secret: String,
    pub(crate) process: u32,
    kind: Kind,
    file: PathBuf,
}

/// What it leads to: the end of a file's name, and the beginning of a pipe's.
type Kind = (&'static str, &'static str);
const AGENT: Kind = ("session.json", r"\\.\pipe\dash-agent-");
const DOOR: Kind = ("door.json", r"\\.\pipe\dash-door-");

fn random() -> Result<String> {
    let mut bytes = [0; 32];
    // SAFETY: A plain buffer of our own.
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    status.ok().context("Windows gave no random numbers")?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

impl Session {
    /// A new secret and a new name. Nobody can find them before `publish`.
    pub fn new(folder: &Path) -> Result<Self> {
        Self::of_kind(AGENT, folder)
    }

    pub(crate) fn door(folder: &Path) -> Result<Self> {
        Self::of_kind(DOOR, folder)
    }

    fn of_kind(kind: Kind, folder: &Path) -> Result<Self> {
        Ok(Self {
            pipe: format!("{}{}", kind.1, random()?),
            secret: random()?,
            process: std::process::id(),
            kind,
            file: folder.join(kind.0),
        })
    }

    pub(crate) fn publish(&self) -> Result<()> {
        let text = json!({
            "pipe": self.pipe, "secret": self.secret, "process": self.process,
        });
        // Another window may have crashed and left its file.
        let _ = fs::remove_file(&self.file);
        fs::write(&self.file, text.to_string()).context("could not write the session")
    }

    pub(crate) fn find(folder: &Path) -> Result<Self> {
        Self::find_kind(AGENT, folder)
    }

    pub(crate) fn find_door(folder: &Path) -> Result<Self> {
        Self::find_kind(DOOR, folder)
    }

    fn find_kind(kind: Kind, folder: &Path) -> Result<Self> {
        let file = folder.join(kind.0);
        let text = fs::read_to_string(&file).context("there is no session")?;
        let value: Value = serde_json::from_str(&text)?;
        let text = |name: &str| {
            let text = value.get(name).and_then(Value::as_str);
            text.map(str::to_owned).context("not a session")
        };
        let pipe = text("pipe")?;
        ensure!(pipe.starts_with(kind.1), "not a pipe of dash");
        let process = value.get("process").and_then(Value::as_u64);
        Ok(Self {
            pipe,
            secret: text("secret")?,
            process: process.and_then(|it| it.try_into().ok()).unwrap_or(0),
            kind,
            file,
        })
    }

    /// The secret is worth nothing after this, because the window forgets it too.
    pub fn end(&self) {
        // Another window may have taken its place.
        let folder = self.file.parent().unwrap_or(Path::new(""));
        let ours = Self::find_kind(self.kind, folder);
        if ours.is_ok_and(|found| found.secret == self.secret) {
            let _ = fs::remove_file(&self.file);
        }
    }

    /// Takes the same time for every wrong secret.
    pub(crate) fn is_right(&self, secret: &str) -> bool {
        let (ours, given) = (self.secret.as_bytes(), secret.as_bytes());
        let differ = |sum, (a, b): (&u8, &u8)| sum | (a ^ b);
        ours.len() == given.len() && ours.iter().zip(given).fold(0, differ) == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_session_has_its_own_secret() {
        let folder = std::env::temp_dir().join(format!("dash-session-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (one, two) = (
            Session::new(&folder).unwrap(),
            Session::new(&folder).unwrap(),
        );
        assert_ne!(one.secret, two.secret);
        assert_eq!(one.secret.len(), 64);
        assert!(one.is_right(&one.secret.clone()));
        for wrong in ["", "x", &two.secret, &one.secret[1..]] {
            assert!(!one.is_right(wrong));
        }
        assert!(Session::find(&folder).is_err());
        one.publish().unwrap();
        two.publish().unwrap();
        assert!(Session::find(&folder).is_ok_and(|found| found == two));
        // The older one does not take away the file of the newer one.
        one.end();
        assert!(Session::find(&folder).is_ok());
        two.end();
        assert!(Session::find(&folder).is_err());
        fs::remove_dir(&folder).unwrap();
    }
}
