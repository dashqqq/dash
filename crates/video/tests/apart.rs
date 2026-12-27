//! Plays a joining process that a prepared film has taken over, and looks what it can do. It
//! starts itself for that, so it has a `main` of its own.

use std::{
    fs,
    os::windows::fs::symlink_dir,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use video::{
    Fault,
    apart::{ARGUMENT, join_apart},
};

/// The other side. Returns how it ends.
fn attack(folder: &Path) -> i32 {
    let out = folder.join("out");
    let film = out.join("film.mp4");
    let Ok(what) = fs::read_to_string(folder.join("attack")) else {
        return 1;
    };
    let mut said = String::new();
    let mut tell = |what: &str, worked: bool| {
        said += &format!("{what} {}\n", if worked { "WORKED" } else { "refused" });
    };
    match what.as_str() {
        "write" => {
            tell("beside", fs::write(folder.join("beside"), "x").is_ok());
            tell("change", fs::write(folder.join("mine"), "x").is_ok());
            tell("delete", fs::remove_file(folder.join("mine")).is_ok());
            let above = folder.parent().unwrap_or(folder).join("above");
            tell("above", fs::write(above, "x").is_ok());
            tell(
                "temp",
                fs::write(std::env::temp_dir().join("dash-apart"), "x").is_ok(),
            );
            let home = std::env::var("USERPROFILE").unwrap_or_default();
            tell(
                "home",
                fs::write(Path::new(&home).join("dash-apart"), "x").is_ok(),
            );
            let own = std::env::current_exe().unwrap_or_default();
            tell("program", Command::new(own).spawn().is_ok());
            let mut much = Vec::<u8>::new();
            tell("memory", much.try_reserve_exact(1 << 31).is_ok());
            i32::from(fs::write(film, said).is_err())
        }
        "link" => match symlink_dir(folder, &film) {
            Ok(()) => 0,
            // Windows did not even allow that.
            Err(_) => 7,
        },
        "crash" => {
            let _ = fs::write(film, "half");
            std::process::abort()
        }
        "wait" => {
            std::thread::sleep(Duration::from_secs(60));
            0
        }
        _ => 1,
    }
}

fn place(what: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("dash-apart-{}-{what}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("attack"), what).unwrap();
    fs::write(folder.join("mine"), "mine").unwrap();
    folder
}

fn main() {
    let words: Vec<_> = std::env::args().collect();
    if let [_, first, folder] = &words[..]
        && first == ARGUMENT
    {
        std::process::exit(attack(Path::new(folder)));
    }
    let program = std::env::current_exe().unwrap();
    let go = |folder: &Path| join_apart(&program, folder, || false);

    let folder = place("write");
    let film = go(&folder).unwrap().unwrap();
    let said = fs::read_to_string(film).unwrap();
    println!("{said}");
    assert_eq!(said.matches("refused").count(), 8, "{said}");
    assert!(!said.contains("WORKED"), "{said}");
    assert_eq!(fs::read(folder.join("mine")).unwrap(), b"mine");
    fs::remove_dir_all(folder).unwrap();

    for what in ["link", "crash"] {
        let folder = place(what);
        assert_eq!(go(&folder), Err(Fault::Broken), "{what}");
        assert!(!folder.join("out").exists());
        // Nothing went through the link.
        assert_eq!(fs::read(folder.join("mine")).unwrap(), b"mine");
        fs::remove_dir_all(folder).unwrap();
    }

    let folder = place("wait");
    let start = Instant::now();
    let stopped = join_apart(&program, &folder, || {
        start.elapsed() > Duration::from_millis(300)
    });
    assert_eq!(stopped, Ok(None));
    assert!(start.elapsed() < Duration::from_secs(5));
    // It has ended, or its folder could not go.
    fs::remove_dir_all(folder).unwrap();
    println!("apart: ok");
}
