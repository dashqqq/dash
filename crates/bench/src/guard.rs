//! No test may open the profile that somebody really uses. Everything here that starts dash asks
//! this first, and it says no unless the profile is certainly one of a test.
//!
//! `bench guard -- WORDS` asks the same for a script that is about to start dash with these
//! words. It starts nothing.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::{Child, Command},
};

use anyhow::{Context, Result, bail, ensure};
use windows::Win32::{
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_LocalAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};

const PROFILE: &str = "--profile";

/// Starts dash, or a setup that will start it, if its profile is one of a test.
pub fn start(command: &mut Command) -> Result<Child> {
    check(command)?;
    Ok(command.spawn()?)
}

pub fn check(command: &Command) -> Result<()> {
    let words: Vec<_> = command.get_args().map(OsStr::to_owned).collect();
    let local = command.get_envs().find(|(name, _)| *name == "LOCALAPPDATA");
    let local = local.and_then(|(_, value)| value).map(PathBuf::from);
    allows(&words, local.as_deref(), &real()?, &std::env::temp_dir())
        .context("dash was not started")
}

/// The folders of the dash that is really used, by what this process was told and by what Windows
/// itself says. Without the second there is no answer, and so no start.
fn real() -> Result<Vec<PathBuf>> {
    // SAFETY: The string is copied, and then freed the way the call asks for.
    let known = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None)?;
        let folder = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        PathBuf::from(folder?)
    };
    let told = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let all = std::iter::once(known).chain(told);
    Ok(all
        .flat_map(|it| [it.join("dash"), it.join("Programs").join("dash")])
        .collect())
}

/// `local` is what the new process is told instead of LOCALAPPDATA, if anything.
fn allows(words: &[OsString], local: Option<&Path>, real: &[PathBuf], tests: &Path) -> Result<()> {
    let mut given = Vec::new();
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        if word == PROFILE {
            given.push(rest.next().context("--profile without a folder")?);
        }
    }
    let profile = match (given.as_slice(), local) {
        ([one], _) => {
            let no_folder = one.is_empty() || one.to_string_lossy().starts_with('-');
            ensure!(!no_folder, "--profile without a folder");
            PathBuf::from(one)
        }
        // Then dash takes the usual place below this one.
        ([], Some(local)) => local.join("dash"),
        ([], None) => bail!("no --profile was given, so it would be the real one"),
        _ => bail!("--profile was given more than once"),
    };
    let profile = whole(&profile)?;
    for real in real {
        let real = whole(real)?;
        let apart = !profile.starts_with(&real) && !real.starts_with(&profile);
        ensure!(apart, "this is the real dash, or a folder around it");
    }
    let tests = whole(tests)?;
    let is_for_tests = profile.starts_with(&tests) && profile != tests;
    ensure!(is_for_tests, "the profile is not in the folder for tests");
    Ok(())
}

/// Where this really is: without links, "..", short names, or other letters. The last parts may
/// be missing.
fn whole(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "not a whole path");
    let mut missing = Vec::new();
    let mut there = path;
    let real = loop {
        // Not only for a missing one: what cannot be read may be a link to anywhere.
        match there.canonicalize() {
            Ok(real) => break real,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("a folder could not be checked"),
        }
        // A link to something that is missing.
        ensure!(
            there.symlink_metadata().is_err(),
            "a link that leads nowhere"
        );
        missing.push(
            there
                .file_name()
                .context("\"..\" behind a missing folder")?,
        );
        there = there.parent().context("no such drive")?;
    };
    let whole = real.join(missing.iter().rev().collect::<PathBuf>());
    Ok(whole.to_string_lossy().to_lowercase().into())
}

/// `bench guard`: shows that this bench has the guard and that it says no. `bench guard -- WORDS`:
/// whether dash may be started with these words.
pub fn run(words: &[String]) -> Result<()> {
    if let [first, words @ ..] = words {
        ensure!(first == "--", "bench guard, or bench guard -- WORDS");
        check(Command::new("dash.exe").args(words))?;
        println!("guard: a profile for tests");
        return Ok(());
    }
    let real = real()?;
    let usual = real[0].join("prototype");
    let test = std::env::temp_dir().join("dash-guard");
    let asked = |words: &[&OsStr]| check(Command::new("dash.exe").args(words)).is_ok();
    let profile = OsStr::new(PROFILE);
    ensure!(!asked(&[]), "a start without a profile was allowed");
    ensure!(!asked(&["--mute".as_ref()]), "the same with an option");
    ensure!(
        !asked(&[profile, usual.as_ref()]),
        "the real one was allowed"
    );
    ensure!(!asked(&[profile, real[0].as_ref()]), "the same, its folder");
    ensure!(
        asked(&[profile, test.as_ref()]),
        "one for tests was refused"
    );
    println!("guard: works, nothing was started");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let id = std::process::id();
            let folder = std::env::temp_dir().join(format!("dash-guard-{name}-{id}"));
            std::fs::create_dir_all(folder.join("Local/dash/prototype")).unwrap();
            std::fs::create_dir_all(folder.join("tests/one")).unwrap();
            Self(folder)
        }

        fn allows(&self, words: &[&str], local: Option<&Path>) -> Result<()> {
            let words: Vec<_> = words.iter().map(OsString::from).collect();
            let real = [
                self.0.join("Local/dash"),
                self.0.join("Local/Programs/dash"),
            ];
            allows(&words, local, &real, &self.0.join("tests"))
        }

        fn takes(&self, profile: &str) -> bool {
            let profile = self.0.join(profile);
            let words = ["--mute", PROFILE, profile.to_str().unwrap(), "--status"];
            self.allows(&words, None).is_ok()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir(self.0.join("tests/link"));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_profile_must_be_given() {
        let folder = Folder::new("given");
        let one = folder.0.join("tests/one");
        let one = one.to_str().unwrap();
        // The words that the script lost on 30 December 2026.
        assert!(folder.allows(&[], None).is_err());
        assert!(folder.allows(&["--mute", "--status"], None).is_err());
        assert!(folder.allows(&[PROFILE], None).is_err());
        assert!(folder.allows(&[PROFILE, ""], None).is_err());
        assert!(folder.allows(&[PROFILE, "--mute"], None).is_err());
        assert!(folder.allows(&[PROFILE, "one"], None).is_err());
        assert!(folder.allows(&[&format!("{PROFILE} {one}")], None).is_err());
        assert!(folder.allows(&[&format!("{PROFILE}={one}")], None).is_err());
        assert!(folder.allows(&[PROFILE, one, PROFILE, one], None).is_err());
        assert!(folder.allows(&[PROFILE, one], None).is_ok());
    }

    #[test]
    fn the_real_one_is_refused_under_each_of_its_names() {
        let folder = Folder::new("names");
        for name in [
            "Local/dash/prototype",
            "Local/dash",
            "Local",
            "",
            "Local/dash/new",
            "LOCAL/Dash/Prototype",
            "tests/../Local/dash/prototype",
            "tests/missing/../../Local/dash/prototype",
            "Local/Programs/dash/data",
            // Not the real one, but not one of a test either.
            "tests",
            "elsewhere",
        ] {
            assert!(!folder.takes(name), "{name}");
        }
        assert!(folder.takes("tests/one") && folder.takes("tests/new/data"));
    }

    #[test]
    fn a_link_to_the_real_one_is_refused() {
        let folder = Folder::new("link");
        let link = folder.0.join("tests").join("link");
        let done = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([&link, &folder.0.join("Local").join("dash")])
            .output()
            .unwrap();
        assert!(done.status.success());
        assert!(!folder.takes("tests/link"));
        assert!(!folder.takes("tests/link/prototype"));
        assert!(!folder.takes("tests/link/new"));
    }

    #[test]
    fn a_made_up_user_needs_no_word() {
        let folder = Folder::new("user");
        assert!(
            folder
                .allows(&[], Some(&folder.0.join("tests/one")))
                .is_ok()
        );
        assert!(folder.allows(&[], Some(&folder.0.join("Local"))).is_err());
        // The word counts, not the folder.
        let usual = folder.0.join("Local/dash/prototype");
        let words = [PROFILE, usual.to_str().unwrap()];
        assert!(
            folder
                .allows(&words, Some(&folder.0.join("tests/one")))
                .is_err()
        );
    }

    /// With a stand-in that would leave a file if it ever ran.
    #[test]
    fn what_is_refused_does_not_run() {
        let folder = Folder::new("runs");
        let trace = folder.0.join("ran");
        let program = |words: &[&OsStr]| {
            let mut command = Command::new("cmd");
            command.args(["/c", "echo", "x", ">"]).arg(&trace);
            command.args(["&", "rem"]).args(words);
            command
        };
        assert!(start(&mut program(&[])).is_err());
        let usual = real().unwrap()[0].join("prototype");
        assert!(start(&mut program(&[PROFILE.as_ref(), usual.as_ref()])).is_err());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!trace.exists());
        let one = folder.0.join("tests/one");
        let mut child = start(&mut program(&[PROFILE.as_ref(), one.as_ref()])).unwrap();
        assert!(child.wait().unwrap().success() && trace.exists());
    }

    /// Whoever adds another start of dash must not forget the guard.
    #[test]
    fn nothing_here_starts_dash_past_it() {
        // Chrome and Edge with a profile of their own, and programs of Windows.
        let others = [
            ("compare.rs", 1),
            ("main.rs", 1),
            ("speed.rs", 1),
            ("guard.rs", 1),
        ];
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for file in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
            let name = file.file_name().into_string().unwrap();
            if !name.ends_with(".rs") {
                continue;
            }
            let text = std::fs::read_to_string(file.path()).unwrap();
            let text = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            let found = text.matches(".spawn()").count();
            let wanted = others.iter().find(|it| it.0 == name).map_or(0, |it| it.1);
            assert_eq!(found, wanted, "{name} starts something without the guard");
        }
    }
}
