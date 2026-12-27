//! What dash does after a power cut with the file of an unfinished download, and with
//! files that only look like one.

use std::{fs, path::Path, thread, time::Duration};

use anyhow::{Context, Result, anyhow, ensure};

use crate::{
    downloads::{Place, drop_and_keep, wait_done},
    leave::{Checks, print},
    processes, site,
};

/// dash accepts changes until 3 seconds after its last look, as the engine's own.
const LATER: Duration = Duration::from_secs(4);

/// What happens to the file while dash is not running. Gets the folder and the file.
type Change = fn(&Path, &Path) -> Result<()>;

struct Case {
    name: &'static str,
    file: &'static str,
    /// The download ends, and the power fails before dash has noted it.
    whole: bool,
    change: Change,
    /// The row after the next start, and what is in the folder. "PART" is what the engine
    /// had written.
    row: &'static str,
    left: &'static str,
}

const CASES: [Case; 9] = [
    Case {
        name: "nobody touched it",
        file: "a",
        whole: false,
        change: |_, _| Ok(()),
        row: "lost",
        left: "a.bin.unfinished PART",
    },
    Case {
        name: "whole, but dash did not know yet",
        file: "b",
        whole: true,
        change: |_, _| Ok(()),
        row: "lost-unsure",
        left: "b.bin whole",
    },
    Case {
        name: "edited",
        file: "c",
        whole: false,
        change: |_, file| {
            thread::sleep(LATER);
            Ok(fs::write(file, "edited")?)
        },
        row: "lost-unsure",
        left: "c.bin 6 bytes",
    },
    Case {
        name: "replaced by another program",
        file: "d",
        whole: false,
        // At once, so only the file itself tells them apart.
        change: |folder, file| {
            fs::write(folder.join("new"), "another")?;
            Ok(fs::rename(folder.join("new"), file)?)
        },
        row: "lost-unsure",
        left: "d.bin 7 bytes",
    },
    Case {
        name: "the new name is taken",
        file: "e",
        whole: false,
        change: |folder, _| Ok(fs::write(folder.join("e.bin.unfinished"), "someone's")?),
        row: "lost",
        left: "e.bin (2).unfinished PART, e.bin.unfinished 9 bytes",
    },
    Case {
        name: "open in another program",
        file: "f",
        whole: false,
        change: |_, _| Ok(()),
        row: "lost-unsure",
        left: "f.bin PART",
    },
    Case {
        name: "read-only",
        file: "g",
        whole: false,
        change: |_, file| protect(file, true),
        row: "lost-unsure",
        left: "g.bin PART",
    },
    Case {
        name: "the folder is gone",
        file: "h",
        whole: false,
        change: |folder, _| Ok(fs::rename(folder, folder.with_file_name("away"))?),
        row: "lost-unreachable",
        left: "h.bin PART",
    },
    Case {
        name: "the file is gone",
        file: "i",
        whole: false,
        change: |_, file| Ok(fs::remove_file(file)?),
        row: "lost",
        left: "",
    },
];

fn protect(file: &Path, readonly: bool) -> Result<()> {
    let mut rights = fs::metadata(file)?.permissions();
    rights.set_readonly(readonly);
    Ok(fs::set_permissions(file, rights)?)
}

pub fn run(port: u16) -> Result<()> {
    let mut checks = Checks::new();
    // Each case is a dash of its own, so not all at once.
    for cases in CASES.chunks(3) {
        thread::scope(|scope| {
            let tests: Vec<_> = cases
                .iter()
                .map(|case| scope.spawn(move || test(port, case).context(case.name)))
                .collect();
            for test in tests {
                checks.extend(test.join().map_err(|_| anyhow!("a test panicked"))??);
            }
            anyhow::Ok(())
        })?;
    }
    print(checks)
}

fn test(port: u16, case: &Case) -> Result<Checks> {
    let place = Place::new()?;
    let file = place.folder.join(format!("{}.bin", case.file));
    let (mut dash, mut log) = place.start(port, &[case.file])?;
    let group = processes::Group::of(&dash.running.child)?;
    log.wait(&dash, "file 1 running")?;
    log.quiet(&dash, 1200);
    if case.whole {
        // dash hears of the end only when it is no longer busy.
        dash.tell("test-busy 15000")?;
        let size = site::file(case.file).len() as u64;
        let mut waited = 0;
        while fs::metadata(&file).map_or(0, |file| file.len()) < size {
            ensure!(waited < 1000, "the file does not grow");
            thread::sleep(Duration::from_millis(10));
            waited += 1;
        }
        thread::sleep(Duration::from_millis(500));
    }
    group.stop()?;
    drop_and_keep(dash, &place)?;
    let part = fs::metadata(&file).context("no part was left")?.len();
    let left = case.left.replace("PART", &format!("{part} bytes"));
    (case.change)(&place.folder, &file)?;
    let reader = (case.row == "lost-unsure" && case.file == "f")
        .then(|| fs::File::open(&file))
        .transpose()?;

    let (mut dash, mut log) = place.start(port, &[])?;
    let row = log.wait(&dash, "file 1 ")?;
    log.wait(&dash, "settled")?;
    let row = row.split(' ').nth(2).unwrap_or_default().to_owned();
    let away = place.folder.with_file_name("away");
    if away.exists() {
        // dash may have made the folder again, and it must be empty then.
        if place.folder.exists() {
            fs::remove_dir(&place.folder)?;
        }
        fs::rename(&away, &place.folder)?;
    }
    let found = place.files()?;
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(20))?;
    drop_and_keep(dash, &place)?;
    drop(reader);

    // Once decided, dash does not come back to it, also when the reason is gone.
    if case.file == "g" {
        protect(&file, false)?;
    }
    let (mut dash, mut log) = place.start(port, &[])?;
    log.wait(&dash, "settled")?;
    log.quiet(&dash, 1500);
    let later = place.files()?;
    // Fetching it again changes nothing that is there.
    dash.tell("download retry 1")?;
    log.wait(&dash, "file 1 starting")?;
    wait_done(&dash, &mut log, 1)?;
    let after = place.files()?;
    dash.tell("quit")?;
    dash.ended_within(Duration::from_secs(20))?;
    let kept = left.split(", ").all(|file| after.contains(file));
    println!("{}: {row}, {found}; fetched again: {after}", case.name);
    let again = after.split(", ").filter(|file| file.ends_with(" whole"));
    let whole = 1 + usize::from(case.whole);
    let expected = left == found && left == later && kept && again.count() == whole;
    ensure!(expected, "expected {left}, found {found}, {later}, {after}");
    Ok(vec![(case.name, row, case.row)])
}
