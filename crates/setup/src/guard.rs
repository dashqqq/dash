//! Tests never reach the dash that is really installed on the PC. A setup for tests has its own
//! place in the registry, and ends at once if it is about to use Windows' real folders. In the
//! setup that users get, all of this is gone.

use std::path::{Path, PathBuf};

use windows::{
    Win32::{
        Foundation::HANDLE,
        Security::TOKEN_QUERY,
        System::Threading::{GetCurrentProcess, OpenProcessToken},
        UI::Shell::GetUserProfileDirectoryW,
    },
    core::{Owned, PWSTR},
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

const NAME: Option<&str> = option_env!("DASH_TEST_ENTRY");
pub const IS_TEST: bool = cfg!(test) || NAME.is_some();

/// Where Windows lists the installed programs of this account.
pub const ENTRY: &str = match NAME {
    Some(name) => name,
    None if cfg!(test) => r"Software\dash-tests\Unit",
    None => r"Software\Microsoft\Windows\CurrentVersion\Uninstall\dash",
};

/// Call this right before anything is written, moved or deleted.
pub fn stay_out(place: &Path) {
    if IS_TEST && is_real(place) {
        eprintln!("A test wanted to use {}. It ends here.", place.display());
        std::process::exit(9);
    }
}

fn is_real(place: &Path) -> bool {
    let Some(home) = home() else {
        // Better no test than one that may be in the wrong place.
        return true;
    };
    let place = small(place);
    let folders = [
        ("Local AppData", r"AppData\Local", r"dash"),
        ("Local AppData", r"AppData\Local", r"Programs\dash"),
        ("AppData", r"AppData\Roaming", "Microsoft"),
        // It is often in OneDrive.
        ("Desktop", "Desktop", ""),
    ];
    folders.into_iter().any(|(name, usual, more)| {
        let set = moved(name, &home).unwrap_or_else(|| home.join(usual));
        [set, home.join(usual)]
            .iter()
            .any(|it| place.starts_with(small(&it.join(more))))
    })
}

/// Where the user has moved this folder to.
fn moved(name: &str, home: &Path) -> Option<PathBuf> {
    const FOLDERS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
    let folders = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(FOLDERS)
        .ok()?;
    let set: String = folders.get_value(name).ok()?;
    match set.to_uppercase().strip_prefix("%USERPROFILE%\\") {
        Some(rest) => Some(home.join(rest)),
        None => Some(set.into()),
    }
}

/// The home of whoever is signed in. Windows' other answers follow the variables of a program,
/// which tests change. This one does not.
fn home() -> Option<PathBuf> {
    let (mut text, mut size) = ([0_u16; 1024], 1024);
    // SAFETY: The token is closed at the end. The buffer has the size that is said.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let token = Owned::new(token);
        let place = PWSTR(text.as_mut_ptr());
        GetUserProfileDirectoryW(*token, Some(place), &mut size).ok()?;
        place.to_string().ok().map(PathBuf::from)
    }
}

fn small(path: &Path) -> PathBuf {
    path.to_string_lossy().to_lowercase().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_real_dash_is_known_whatever_a_test_changes() {
        let home = home().unwrap();
        let real = [
            r"AppData\Local\dash\prototype",
            r"AppData\Local\Programs\dash\dash.exe",
            r"APPDATA\LOCAL\PROGRAMS\Dash",
            r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs\dash.lnk",
            r"Desktop\dash.lnk",
        ];
        assert!(real.iter().all(|it| is_real(&home.join(it))));
        let made_up = std::env::temp_dir().join("made-up");
        // SAFETY: Windows itself guards its variables against other threads.
        unsafe { std::env::set_var("USERPROFILE", &made_up) };
        assert!(real.iter().all(|it| is_real(&home.join(it))));
        assert!(!real.iter().any(|it| is_real(&made_up.join(it))));
        assert!(ENTRY.starts_with(r"Software\dash-tests\"));
    }
}
