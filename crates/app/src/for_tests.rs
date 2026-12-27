//! `--control` lets another program drive dash through its standard input. So it works only with
//! a profile that was made for that, and never with the user's own.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

/// A profile with this file in it was made for tests. dash writes it only into a folder that was
/// empty, so no profile that somebody has used gets one.
const MARK: &str = "for-tests";

/// `own` are folders of the user, with everything in them.
pub fn check(profile: &Path, own: &[PathBuf]) -> Result<()> {
    const NO: &str = "--control works only with a separate profile for tests, never with one that \
                      was used normally";
    let inside = |folder: &Path| own.iter().any(|own| folder.starts_with(own));
    ensure!(!inside(profile), NO);
    std::fs::create_dir_all(profile).context("could not create the profile")?;
    // The same folder under another name: other letters, a link, "..", or a short name.
    let real = profile.canonicalize()?;
    let real_own = own.iter().filter_map(|own| own.canonicalize().ok());
    ensure!(!real_own.into_iter().any(|own| real.starts_with(own)), NO);
    let mark = real.join(MARK);
    if !mark.is_file() {
        ensure!(std::fs::read_dir(&real)?.next().is_none(), NO);
        std::fs::write(mark, "Tests may drive a dash that uses this folder.\n")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_profile_for_tests_can_be_driven() {
        let place = std::env::temp_dir().join(format!("dash-for-tests-{}", std::process::id()));
        let own = place.join("dash");
        let usual = own.join("prototype");
        std::fs::create_dir_all(&usual).unwrap();
        let allows = |folder: &Path| check(folder, std::slice::from_ref(&own)).is_ok();

        // Also when it is empty, and under each of its names.
        assert!(!allows(&usual));
        assert!(!allows(&own));
        assert!(!allows(&own.join("new")));
        assert!(!own.join("new").exists());
        assert!(!allows(&place.join("DASH").join("Prototype")));
        assert!(!allows(
            &place.join("x").join("..").join("dash").join("prototype")
        ));
        // Not even with the mark in it.
        std::fs::write(usual.join(MARK), "").unwrap();
        assert!(!allows(&usual));

        let new = place.join("new");
        assert!(allows(&new) && allows(&new));
        // A copy of the user's profile, for example.
        let copy = place.join("copy");
        std::fs::create_dir(&copy).unwrap();
        std::fs::write(copy.join("dash.db"), "").unwrap();
        assert!(!allows(&copy));
        assert_eq!(std::fs::read_dir(&copy).unwrap().count(), 1);
        std::fs::remove_dir_all(&place).unwrap();
    }
}
