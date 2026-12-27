//! The files of uBlock Origin Lite. dash does not contain them: after a click it downloads
//! the official release, or the user chooses the file. Only that exact file is accepted.

use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use sha2::{Digest, Sha256};

pub const VERSION: &str = "2026.1223.54";
pub const FILE: &str = "uBOLite_2026.1223.54.edge.zip";
pub const RELEASE: &str = "https://github.com/uBlockOrigin/uBOL-home/releases/tag/2026.1223.54";
/// Where the page above has that file.
pub const ADDRESS: &str = "https://github.com/uBlockOrigin/uBOL-home/releases/download/\
                           2026.1223.54/uBOLite_2026.1223.54.edge.zip";
/// As published with the release.
const SHA256: &str = "aafc18859c7945eb4d1c93d6833c2e8f97a9328867b6dc0105eff4cd9235bef7";
/// The real file has 9 MB.
const LARGEST: u64 = 64 << 20;
/// No console window appears.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Where dash keeps the unpacked files, and whether they were there at the start.
#[derive(Clone, Debug, Default)]
pub struct BlockerFiles {
    pub folder: PathBuf,
    pub there: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Unreadable,
    /// Not the file that was tested with dash, whatever its name.
    OtherFile,
    Unpacking,
    Download,
    Stopped,
}

impl Problem {
    pub fn text(self) -> &'static str {
        match self {
            Self::Unreadable => "The file could not be read.",
            Self::OtherFile => "That is not the file dash was tested with. Nothing was changed.",
            Self::Unpacking => "The file could not be unpacked.",
            Self::Download => {
                "The download did not work. Check the connection and try again, or choose the file."
            }
            Self::Stopped => "Stopped. Nothing was changed.",
        }
    }
}

impl BlockerFiles {
    pub fn find(profile: &Path) -> Self {
        let folder = profile.join("ublock-origin-lite");
        let there = folder.join("manifest.json").is_file();
        Self { folder, there }
    }

    /// Checks and unpacks the release. Slow.
    pub fn install(&self, zip: &Path) -> Result<(), Problem> {
        let size = fs::metadata(zip).map_err(|_| Problem::Unreadable)?.len();
        if size > LARGEST {
            return Err(Problem::OtherFile);
        }
        // What is checked is what is unpacked, even if the file changes meanwhile.
        let content = fs::read(zip).map_err(|_| Problem::Unreadable)?;
        self.install_content(&content)
    }

    /// Downloads the release, then as `install`. `tell` gets the part that is there, from 0
    /// to 1, and ends it by returning `false`. Slow.
    pub fn download(&self, url: &str, mut tell: impl FnMut(f32) -> bool) -> Result<(), Problem> {
        let content = netcheck::fetch(url, LARGEST as usize, |there, whole| {
            tell(whole.map_or(0., |whole| there as f32 / whole.max(1) as f32))
        });
        let content = content.map_err(|trouble| {
            tracing::warn!(?trouble, "the ad blocker could not be downloaded");
            match trouble {
                netcheck::Trouble::Stopped => Problem::Stopped,
                netcheck::Trouble::TooLarge => Problem::OtherFile,
                _ => Problem::Download,
            }
        })?;
        self.install_content(&content)
    }

    fn install_content(&self, content: &[u8]) -> Result<(), Problem> {
        if hash(content) != SHA256 {
            return Err(Problem::OtherFile);
        }
        self.unpack(content).map_err(|error| {
            tracing::error!(%error, "the ad blocker could not be unpacked");
            Problem::Unpacking
        })
    }

    fn unpack(&self, content: &[u8]) -> std::io::Result<()> {
        let beside = |ending| self.folder.with_extension(ending);
        let (new, old, zip) = (beside("new"), beside("old"), beside("zip"));
        for left in [&new, &old] {
            if left.exists() {
                fs::remove_dir_all(left)?;
            }
        }
        fs::create_dir_all(&new)?;
        fs::write(&zip, content)?;
        // Part of Windows since 2018.
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let done = Command::new(Path::new(&windows).join(r"System32\tar.exe"))
            .arg("-xf")
            .arg(&zip)
            .arg("-C")
            .arg(&new)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        fs::remove_file(&zip)?;
        if !done.success() || !new.join("manifest.json").is_file() {
            return Err(std::io::Error::other("tar did not unpack it"));
        }
        if self.folder.exists() {
            fs::rename(&self.folder, &old)?;
        }
        fs::rename(&new, &self.folder)?;
        if old.exists() {
            // Only takes up space.
            let _ = fs::remove_dir_all(&old);
        }
        Ok(())
    }
}

fn hash(content: &[u8]) -> String {
    let hash = Sha256::digest(content);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_tested_file_is_accepted() {
        let profile = std::env::temp_dir().join(format!("dash-blocker-{}", std::process::id()));
        fs::create_dir_all(&profile).unwrap();
        let files = BlockerFiles::find(&profile);
        assert!(!files.there);
        let zip = profile.join(FILE);
        assert_eq!(files.install(&zip), Err(Problem::Unreadable));
        fs::write(&zip, "PK something else").unwrap();
        assert_eq!(files.install(&zip), Err(Problem::OtherFile));
        assert!(!files.folder.exists());
        fs::remove_dir_all(&profile).unwrap();
    }

    #[test]
    fn the_hash_is_the_usual_one() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(hash(b""), empty);
        assert!(FILE.contains(VERSION) && RELEASE.ends_with(VERSION));
        let page = RELEASE.replace("/tag/", "/download/");
        assert_eq!(ADDRESS, format!("{page}/{FILE}"));
    }
}
