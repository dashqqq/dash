//! `bench install`: the real installer and uninstaller, pressed like a user would. Their folders are
//! throwaway ones, and the setup for tests is built with `DASH_TEST_ENTRY`, so that it writes beside
//! Windows' list of apps and not into it. An update with real data is in `upgrade.rs`.

use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use windows::{
    Win32::{
        Foundation::{HANDLE, LPARAM, RECT, WAIT_OBJECT_0, WPARAM},
        System::Threading::{
            OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_WIN32,
            PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE, QueryFullProcessImageNameW,
            TerminateProcess, WaitForSingleObject,
        },
        UI::{
            Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_SPACE, VK_TAB},
            WindowsAndMessaging::{
                BM_CLICK, GetDlgItem, PostMessageW, SendMessageW, WM_CLOSE, WM_DPICHANGED,
            },
        },
    },
    core::{Owned, PWSTR},
};

use crate::{
    Profile,
    hand::Hand,
    leave::{Checks, print},
    place::windows_of,
};

pub const NO_WINDOW: u32 = 0x0800_0000;
const SYNCHRONIZE_IT: PROCESS_ACCESS_RIGHTS = PROCESS_ACCESS_RIGHTS(0x0010_0000);

/// The setup for tests is built with another entry in the list of programs than the real one.
pub fn entry() -> Result<String> {
    let name = std::env::var("DASH_TEST_ENTRY").context("DASH_TEST_ENTRY is not set")?;
    ensure!(
        name.starts_with(r"Software\dash-tests\"),
        "not an entry for tests"
    );
    Ok(format!(r"HKCU\{name}"))
}

pub fn make_icon(at: &Path, program: &Path) -> Result<()> {
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.Hotkey='CTRL+ALT+D';$s.Description='Mine';$s.Save()",
        at.display(),
        program.display()
    );
    let done = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .creation_flags(NO_WINDOW)
        .status()?;
    ensure!(done.success() && at.is_file(), "no icon");
    Ok(())
}

/// Whether a setup writes to the place in the registry that tests have, and to no other.
fn is_for_tests(setup: &[u8]) -> bool {
    let has = |what: &[u8]| setup.windows(what.len()).any(|it| it == what);
    has(br"Software\dash-tests\") && !has(br"CurrentVersion\Uninstall\dash")
}

/// The folders of a made-up user.
pub struct Place {
    pub home: PathBuf,
    pub local: PathBuf,
    pub roaming: PathBuf,
}

impl Place {
    /// Stops the test before it could reach the dash that is really installed here.
    fn check(&self, program: &Path) {
        for folder in [&self.home, &self.local, &self.roaming] {
            let is_ours = folder.starts_with(std::env::temp_dir());
            assert!(is_ours, "{} is not a folder of a test", folder.display());
        }
        // dash itself is told by its folders. A setup also writes into the registry.
        if program.file_name().is_none_or(|it| it != "dash.exe") {
            let bytes = std::fs::read(program).expect("a setup");
            let what = program.display();
            assert!(is_for_tests(&bytes), "{what} is not built for tests");
        }
    }

    pub fn command(&self, program: &Path) -> Command {
        self.check(program);
        let mut command = Command::new(program);
        command
            // The desktop is in here.
            .env("USERPROFILE", &self.home)
            .env("LOCALAPPDATA", &self.local)
            .env("APPDATA", &self.roaming)
            .env("TEMP", self.home.join("temp"))
            .env("TMP", self.home.join("temp"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        crate::guard::check(&command).expect("folders of a test");
        command
    }

    /// As beta.1 leaves it, under the name that the setup for tests uses.
    pub fn write_entry(&self, version: &str) -> Result<()> {
        let folder = self.programs().display().to_string();
        for (name, value) in [
            ("DisplayName", "dash"),
            ("DisplayVersion", version),
            ("InstallLocation", &folder),
        ] {
            let done = Command::new("reg")
                .args(["add", &entry()?, "/v", name, "/d", value, "/f"])
                .creation_flags(NO_WINDOW)
                .output()?;
            ensure!(done.status.success(), "the entry could not be written");
        }
        Ok(())
    }

    pub fn programs(&self) -> PathBuf {
        self.local.join("Programs").join("dash")
    }

    pub fn data(&self) -> PathBuf {
        self.local.join("dash").join("prototype")
    }

    pub fn shortcut(&self) -> PathBuf {
        self.roaming
            .join(r"Microsoft\Windows\Start Menu\Programs\dash.lnk")
    }

    pub fn desktop_icon(&self) -> PathBuf {
        self.home.join("Desktop").join("dash.lnk")
    }

    /// What is installed, in short.
    fn state(&self) -> String {
        let there = |yes: bool| if yes { "yes" } else { "no" };
        format!(
            "program {}, shortcut {}, in the list {}, data {}",
            there(self.programs().join("dash.exe").exists()),
            there(self.shortcut().exists()),
            there(listed().is_some()),
            there(self.data().exists())
        )
    }
}

/// What Windows' list of apps says, if dash is in it.
fn listed() -> Option<String> {
    let asked = Command::new("reg")
        .args(["query", &entry().ok()?])
        .creation_flags(NO_WINDOW)
        .output()
        .ok()?;
    asked
        .status
        .success()
        .then(|| String::from_utf8_lossy(&asked.stdout).into_owned())
}

/// Ends only the process that was started here, if a check fails halfway.
pub struct Running(pub Child);

impl Drop for Running {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

impl Running {
    pub fn end(mut self) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(30);
        while Instant::now() < end {
            if self.0.try_wait()?.is_some() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(50));
        }
        anyhow::bail!("it is still open after 30 s")
    }
}

/// The window of an installer or uninstaller that this test has started.
pub struct Setup {
    pub program: Running,
    pub hand: Hand,
}

impl Setup {
    pub fn open(place: &Place, program: &Path) -> Result<Self> {
        Self::with(&mut place.command(program))
    }

    pub fn with(command: &mut Command) -> Result<Self> {
        let program = Running(crate::guard::start(command)?);
        let end = Instant::now() + Duration::from_secs(20);
        while windows_of(&[program.0.id()]).is_empty() {
            ensure!(Instant::now() < end, "there is no window");
            thread::sleep(Duration::from_millis(50));
        }
        thread::sleep(Duration::from_millis(300));
        let hand = Hand::new(program.0.id())?;
        Ok(Self { program, hand })
    }

    /// Everything that a screen reader finds.
    fn words(&self) -> Result<String> {
        let all = self.hand.things()?;
        Ok(all.into_iter().map(|it| it.name + " / ").collect())
    }

    /// Waits until the window says this.
    pub fn says(&mut self, text: &str) -> Result<String> {
        let end = Instant::now() + Duration::from_secs(30);
        let mut last = String::new();
        loop {
            let words = self.words()?;
            if let Some(code) = self.program.0.try_wait()? {
                anyhow::bail!(
                    "it ended with {:#x} before it said \"{text}\"",
                    code.code().unwrap_or(-1)
                );
            }
            // The parts of the window are read one after the other, and it can change in between.
            if words.contains(text) && words == last {
                println!("     {words}");
                return Ok(words);
            }
            if words.contains(text) && last.contains(text) {
                println!("     it was still changing: {last}");
            }
            ensure!(Instant::now() < end, "it does not say \"{text}\": {words}");
            last = words;
            thread::sleep(Duration::from_millis(30));
        }
    }

    pub fn press(&mut self, button: &str) -> Result<()> {
        println!("     [{button}]");
        self.hand.press(&format!("button:{button}")).map(drop)
    }

    /// Presses the main button and then the other one at once, before the work is done. Faster than
    /// any hand, so these two are not presses of a mouse.
    pub fn stop_at_once(&self) -> Result<()> {
        for id in [20, 2] {
            // SAFETY: Buttons of a window that this test has started.
            unsafe {
                let button = GetDlgItem(Some(self.hand.main()?), id)?;
                PostMessageW(Some(button), BM_CLICK, WPARAM(0), LPARAM(0))?;
            }
        }
        Ok(())
    }

    pub fn close(self) -> Result<()> {
        // SAFETY: As above.
        unsafe { PostMessageW(Some(self.hand.main()?), WM_CLOSE, WPARAM(0), LPARAM(0)) }?;
        self.program.end()
    }
}

/// A dash that the installer has started. It is ended through its handle if a check fails.
pub struct Started(Owned<HANDLE>, u32);

impl Started {
    pub fn id(&self) -> u32 {
        self.1
    }

    /// Nothing else can have started this one: it lies in a folder of this test.
    pub fn from(program: &Path) -> Result<Self> {
        let end = Instant::now() + Duration::from_secs(20);
        while !program.exists() && Instant::now() < end {
            thread::sleep(Duration::from_millis(50));
        }
        let wanted = std::fs::canonicalize(program)?;
        loop {
            for process in crate::processes::all()? {
                let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | SYNCHRONIZE_IT;
                // SAFETY: The handle is owned at once. The buffer has the size that is said.
                let (handle, name) = unsafe {
                    let Ok(handle) = OpenProcess(access, false, process) else {
                        continue;
                    };
                    let handle = Owned::new(handle);
                    let (mut name, mut size) = ([0; 1024], 1024);
                    let text = PWSTR(name.as_mut_ptr());
                    let _ =
                        QueryFullProcessImageNameW(*handle, PROCESS_NAME_WIN32, text, &mut size);
                    (handle, String::from_utf16_lossy(&name[..size as usize]))
                };
                let same = std::fs::canonicalize(name).is_ok_and(|it| it == wanted);
                if same && !windows_of(&[process]).is_empty() {
                    thread::sleep(Duration::from_secs(3));
                    return Ok(Self(handle, process));
                }
            }
            ensure!(Instant::now() < end, "dash was not started");
            thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn close(self) -> Result<()> {
        let hand = Hand::new(self.1)?;
        // SAFETY: A window of the dash that this test's installer has started.
        let done = unsafe {
            PostMessageW(Some(hand.main()?), WM_CLOSE, WPARAM(0), LPARAM(0))?;
            WaitForSingleObject(*self.0, 30_000)
        };
        ensure!(done == WAIT_OBJECT_0, "dash does not close");
        thread::sleep(Duration::from_secs(3));
        Ok(())
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        // SAFETY: The process of this handle was started by this test's installer. It has mostly ended.
        let _ = unsafe { TerminateProcess(*self.0, 1) };
    }
}

/// The installed dash as from the Start menu, without any option.
fn open(place: &Place, words: &[&str]) -> Result<(Running, Hand)> {
    let mut command = place.command(&place.programs().join("dash.exe"));
    let mut dash = Running(crate::guard::start(command.args(words))?);
    let end = Instant::now() + Duration::from_secs(20);
    while windows_of(&[dash.0.id()]).is_empty() {
        ensure!(Instant::now() < end, "dash has no window");
        thread::sleep(Duration::from_millis(100));
    }
    thread::sleep(Duration::from_secs(4));
    if let Some(end) = dash.0.try_wait()? {
        anyhow::bail!("dash ended by itself: {end}");
    }
    let hand = Hand::new(dash.0.id())?;
    Ok((dash, hand))
}

fn close(dash: Running, hand: &Hand) -> Result<()> {
    // SAFETY: A window of the dash that this test has started.
    unsafe { PostMessageW(Some(hand.main()?), WM_CLOSE, WPARAM(0), LPARAM(0)) }?;
    dash.end()?;
    // The engine lets go of its files a little later.
    thread::sleep(Duration::from_secs(3));
    Ok(())
}

fn has(hand: &Hand, words: &str) -> Result<String> {
    // dash makes the list for screen readers when it is first asked for it, so the first answer
    // can hold the frame of the window only.
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let found = hand.things()?.iter().any(|it| it.name.contains(words));
        if found || Instant::now() > end {
            return Ok(found.to_string());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

pub fn run(port: u16) -> Result<()> {
    let from = |name: &str| std::env::var_os(name).with_context(|| format!("{name} is not set"));
    let new = PathBuf::from(from("DASH_TEST_SETUP")?);
    let old = PathBuf::from(from("DASH_TEST_OLD")?);
    let version = std::env::var("DASH_TEST_VERSION").context("DASH_TEST_VERSION is not set")?;
    entry()?;
    ensure!(listed().is_none(), "an entry of another test is there");
    let home = Profile::new()?;
    let place = Place {
        home: home.0.clone(),
        local: home.0.join("local"),
        roaming: home.0.join("roaming"),
    };
    std::fs::create_dir_all(place.home.join("temp"))?;
    std::fs::create_dir_all(place.shortcut().parent().context("a folder")?)?;
    std::fs::create_dir_all(&place.local)?;
    std::fs::create_dir_all(place.home.join("Desktop"))?;
    // See `upgrade.rs`.
    std::fs::create_dir_all(place.home.join("AppData/Local"))?;
    std::fs::create_dir_all(place.home.join("AppData/LocalLow"))?;
    let result = steps(&place, &old, &new, &version, port);
    let bad = |all: &Checks| all.iter().any(|(_, found, wanted)| found != wanted);
    if result.as_ref().map_or(true, bad)
        && let Some(folder) = std::env::var_os("DASH_TEST_KEEP")
    {
        let _ = crate::upgrade::copy_folder(&place.home, Path::new(&folder));
    }
    // Whatever happened, the list of apps is as before.
    if listed().is_some() {
        Command::new("reg")
            .args(["delete", &entry()?, "/f"])
            .creation_flags(NO_WINDOW)
            .output()?;
    }
    print(result?)
}

fn steps(place: &Place, old: &Path, new: &Path, version: &str, port: u16) -> Result<Checks> {
    let mut checks = Checks::new();
    let is = |yes: bool| yes.to_string();
    let program = place.programs().join("dash.exe");
    const NOTHING: &str = "program no, shortcut no, in the list no, data no";
    const ALL: &str = "program yes, shortcut yes, in the list yes, data yes";

    // A first look, options, and no.
    let mut setup = Setup::open(place, new)?;
    let words = setup.says("Install dash")?;
    checks.push((
        "the version in the title",
        is(words.contains(version)),
        "true",
    ));
    let second = crate::guard::start(&mut place.command(new)).map(Running)?;
    second.end()?;
    checks.push((
        "a second setup gives way",
        is(setup.words()?.contains("Install")),
        "true",
    ));
    // As when it is moved to a screen with another scaling, and back.
    for dpi in [120, 144, 192, 96] {
        // Windows copies this place to the other program, and sends nothing without one.
        let place = RECT::default();
        // SAFETY: A window of this test. The place outlives the call.
        unsafe {
            let told = WPARAM(dpi << 16 | dpi);
            let place = LPARAM(&raw const place as isize);
            SendMessageW(setup.hand.main()?, WM_DPICHANGED, Some(told), Some(place));
        }
        let [left, _, right, _] = setup.hand.find("button:Install")?.place;
        let wide = (right - left) * 96 / dpi as i32;
        checks.push(("the button at another scaling", wide.to_string(), "280"));
    }
    setup.press("Options")?;
    setup.says("Folder")?;
    setup.hand.press("Put an icon on the desktop")?;
    let things = setup.hand.things()?;
    let on = |name: &str| {
        let found = things.iter().find(|it| it.name.starts_with(name));
        format!("{:?}", found.and_then(|it| it.on))
    };
    checks.push((
        "start menu, for a screen reader",
        on("Show dash in the Start"),
        "Some(true)",
    ));
    checks.push((
        "desktop, for a screen reader",
        on("Put an icon"),
        "Some(true)",
    ));
    setup.press("Done")?;
    setup.says("Install dash")?;
    setup.close()?;
    checks.push(("closed without installing", place.state(), NOTHING));

    // Changing one's mind in the middle.
    let mut setup = Setup::open(place, new)?;
    setup.stop_at_once()?;
    setup.says("Nothing on your PC was changed")?;
    checks.push(("stopped in the middle", place.state(), NOTHING));
    checks.push((
        "and no folder is left",
        is(place.programs().exists()),
        "false",
    ));
    setup.close()?;

    // Where only an administrator may write.
    let silent = |words: &[&str]| -> Result<String> {
        let done = place.command(new).arg("--silent").args(words).status()?;
        Ok(done.code().unwrap_or(-1).to_string())
    };
    let base = std::env::var("ProgramFiles")?;
    checks.push((
        "not allowed",
        silent(&[&format!(r"--folder={base}\dash-test")])?,
        "1",
    ));
    checks.push(("no such drive", silent(&[r"--folder=Q:\dash"])?, "1"));
    checks.push(("not a folder", silent(&["--folder=dash"])?, "1"));
    checks.push(("nothing came of it", place.state(), NOTHING));

    // The keyboard alone: Tab to Options and back, then Enter.
    let mut setup = Setup::open(place, new)?;
    setup.says("Install dash")?;
    setup.hand.key(VK_TAB.0)?;
    setup.hand.key(VK_SPACE.0)?;
    setup.says("Folder")?;
    setup.hand.key(VK_ESCAPE.0)?;
    setup.says("Install dash")?;
    // The focus was on a button that has gone, so it is on the main one again.
    setup.hand.key(VK_RETURN.0)?;
    let words = setup.says("dash is installed")?;
    checks.push(("where to find it", is(words.contains("Start menu")), "true"));
    setup.press("Start dash")?;
    let dash = Started::from(&program)?;
    setup.program.end()?;
    checks.push(("it starts dash", place.state(), ALL));
    dash.close()?;
    let right = std::fs::read(&program)?;
    let mut setup = Setup::open(place, &place.programs().join("dash-uninstall.exe"))?;
    let words = setup.says("Remove dash?")?;
    checks.push((
        "it offers to keep the data",
        is(words.contains("keep my data")),
        "true",
    ));
    setup.press("Cancel")?;
    setup.program.end()?;
    checks.push(("cancelled", place.state(), ALL));
    let mut setup = Setup::open(place, &place.programs().join("dash-uninstall.exe"))?;
    setup.says("Remove dash?")?;
    setup.hand.press("Delete my data")?;
    setup.says("Remove dash and delete my data")?;
    setup.press("Remove dash and delete")?;
    setup.says("Your data is deleted too")?;
    setup.press("Close")?;
    setup.program.end()?;
    checks.push(("all gone", place.state(), NOTHING));

    // An earlier version, with a tab.
    std::fs::create_dir_all(place.programs())?;
    for file in std::fs::read_dir(old)? {
        let file = file?;
        std::fs::copy(file.path(), place.programs().join(file.file_name()))?;
    }
    make_icon(&place.shortcut(), &program)?;
    place.write_entry("0.1.0-beta.1")?;
    let story = format!("http://127.0.0.1:{port}/story");
    let (dash, hand) = open(place, &["--tab", &story])?;
    let name = "A story";
    checks.push(("its tab", has(&hand, name)?, "true"));
    checks.push(("the old version runs", place.state(), ALL));
    let old_program = std::fs::read(&program)?;
    let same = |what: &[u8]| is(std::fs::read(&program).unwrap_or_default() == what);

    let mut setup = Setup::open(place, new)?;
    let words = setup.says("Update dash")?;
    checks.push((
        "it says that all stays",
        is(words.contains("settings all stay")),
        "true",
    ));
    checks.push(("silent neither", silent(&[])?, "1"));
    setup.close()?;
    checks.push(("silent says why", silent(&[])?, "2"));
    checks.push(("not while dash is open", same(&old_program), "true"));
    let mut setup = Setup::open(place, new)?;
    setup.press("Close dash and update")?;
    dash.end()?;
    let dash = Started::from(&program)?;
    setup.program.end()?;
    dash.close()?;
    // What an even newer dash has written, this one may not be able to read.
    place.write_entry("9.0.0")?;
    let mut setup = Setup::open(place, new)?;
    setup.press("Update")?;
    setup.says("You have a newer dash")?;
    setup.close()?;
    checks.push(("silent refuses as well", silent(&[])?, "1"));
    place.write_entry(version)?;
    checks.push(("updated", same(&right), "true"));
    let names = std::fs::read_dir(place.programs())?.flatten();
    let mut names: Vec<_> = names.map(|it| it.file_name().into_string()).collect();
    names.sort();
    let names: Vec<_> = names.into_iter().flatten().collect();
    checks.push((
        "its files",
        names.join(" "),
        "INSTALL.txt LICENSE-APACHE LICENSE-MIT PRIVACY.txt THIRD-PARTY-NOTICES.txt \
         dash-uninstall.exe dash.exe",
    ));
    let mut setup = Setup::open(place, new)?;
    setup.says("is here already")?;
    setup.stop_at_once()?;
    setup.says("Nothing on your PC was changed")?;
    checks.push(("stopped, the old one still works", same(&right), "true"));
    setup.close()?;
    let entry = listed().unwrap_or_default();
    checks.push(("its version", entry.contains(version).to_string(), "true"));
    let (dash, mut hand) = open(place, &[])?;
    checks.push(("the tab is there again", has(&hand, name)?, "true"));

    hand.press("button:Menu")?;
    thread::sleep(Duration::from_millis(500));
    hand.press("row:Settings")?;
    thread::sleep(Duration::from_millis(1200));
    checks.push(("Settings", has(&hand, &format!("dash {version}"))?, "true"));
    for section in ["Downloads", "Privacy", "Experimental"] {
        // The button at the top has the same name.
        let Some(thing) = hand
            .things()?
            .into_iter()
            .rev()
            .find(|it| it.name == section)
        else {
            println!("     there is no section {section}");
            continue;
        };
        let (x, y) = thing.middle();
        hand.press_at(x, y, crate::hand::Button::Left)?;
        thread::sleep(Duration::from_millis(900));
        for thing in hand.things()? {
            let Some(on) = thing.on else { continue };
            println!("     {section}: {:?} is {on}", thing.name);
            let off = [
                "Offer to save new passwords",
                "Fill in passwords that I bring",
                "Agent mode",
            ];
            if let Some(name) = off.into_iter().find(|it| thing.name == *it) {
                checks.push((name, on.to_string(), "false"));
            }
        }
        if let Some(folder) = std::env::var_os("DASH_TEST_PICTURES") {
            let (_, wide, points) = hand.picture()?;
            let file = Path::new(&folder).join(format!("installed-{section}.bmp"));
            crate::pictures::save(&file, wide, &points)?;
        }
    }
    close(dash, &hand)?;

    let uninstaller = place.programs().join("dash-uninstall.exe");
    let other = place.local.join("dash").join("mine.txt");
    std::fs::write(&other, "mine")?;
    let (dash, hand) = open(place, &[])?;
    let mut setup = Setup::open(place, &uninstaller)?;
    setup.press("Remove dash")?;
    setup.says("dash is still open")?;
    checks.push(("not removed while dash is open", place.state(), ALL));
    close(dash, &hand)?;
    // The answer that is chosen from the start.
    setup.press("Try again")?;
    setup.says("Your data waits here")?;
    setup.press("Close")?;
    setup.program.end()?;
    const KEPT: &str = "program no, shortcut no, in the list no, data yes";
    checks.push(("removed, the data stays", place.state(), KEPT));
    checks.push(("its folder is gone", is(place.programs().exists()), "false"));

    // Without a window, on another drive, with an icon on the desktop.
    let far =
        Far(std::env::current_dir()?.join(format!(r"target\dash-test-{}", std::process::id())));
    let to = format!("--folder={}", far.0.join("dash").display());
    checks.push((
        "silent",
        silent(&[&to, "--desktop", "--no-start-menu"])?,
        "0",
    ));
    let there = std::fs::read(far.0.join(r"dash\dash.exe")).unwrap_or_default() == right;
    checks.push(("on another drive", is(there), "true"));
    checks.push(("on the desktop", is(place.desktop_icon().exists()), "true"));
    checks.push((
        "not in the Start menu",
        is(place.shortcut().exists()),
        "false",
    ));
    let mut setup = Setup::open(place, new)?;
    setup.says("Update dash")?;
    setup.close()?;
    let uninstaller = far.0.join(r"dash\dash-uninstall.exe");
    place.command(&uninstaller).arg("--silent").status()?;
    let end = Instant::now() + Duration::from_secs(20);
    // A copy of it goes on, because no program can delete itself.
    while far.0.join("dash").exists() && Instant::now() < end {
        thread::sleep(Duration::from_millis(100));
    }
    checks.push(("silently removed", is(far.0.join("dash").exists()), "false"));
    checks.push(("its icon too", is(place.desktop_icon().exists()), "false"));
    checks.push(("the data stays", place.state(), KEPT));

    checks.push(("silent, the usual way", silent(&[])?, "0"));
    let (dash, hand) = open(place, &[])?;
    checks.push((
        "installed again, the tab is there",
        has(&hand, name)?,
        "true",
    ));
    close(dash, &hand)?;
    let uninstaller = place.programs().join("dash-uninstall.exe");
    let done = place
        .command(&uninstaller)
        .args(["--silent", "--delete-data"])
        .status()?;
    checks.push(("silently removed with the data", is(done.success()), "true"));
    checks.push(("nothing is left", place.state(), NOTHING));
    let mine = std::fs::read(&other).unwrap_or_default() == b"mine";
    checks.push(("another file stays", mine.to_string(), "true"));
    Ok(checks)
}

/// A folder on another drive than the one for temporary files. Only this test puts something there.
struct Far(PathBuf);

impl Drop for Far {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setup_of_the_users_is_never_started() {
        assert!(is_for_tests(br"..Software\dash-tests\Uninstall.."));
        assert!(!is_for_tests(b"a setup without any"));
        let real = br"Software\Microsoft\Windows\CurrentVersion\Uninstall\dash";
        assert!(!is_for_tests(real));
        assert!(!is_for_tests(
            &[br"Software\dash-tests\".as_slice(), real].concat()
        ));
    }

    #[test]
    #[should_panic(expected = "is not a folder of a test")]
    fn real_folders_are_refused() {
        let real = PathBuf::from(r"C:\Users\somebody\AppData\Local");
        let place = Place {
            home: real.clone(),
            local: real.clone(),
            roaming: real,
        };
        let _ = place.command(Path::new("dash.exe"));
    }
}
