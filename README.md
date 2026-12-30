# dash

A web browser for Windows 10 and 11, with tabs that sleep and a small cat called Bo.
It is written in Rust, draws its own interface with GPUI, and shows pages with Microsoft WebView2,
the engine of Edge.

> **This is an early test version, 0.1.0-beta.3.** It has been tested on one PC only and is not signed for Windows.
> Keep your usual browser, and don't keep anything in dash that you couldn't lose.

![The first start of dash](docs/pictures/new-tab-light.png)

| Dark | Setup |
|---|---|
| ![dash in dark colors](docs/pictures/pages-dark.png) | ![The setup window](docs/pictures/setup.png) |

The pages in these pictures are made up. The pictures are from beta.1.

## What it does

- **Tabs that sleep.** Tabs in the background are paused after 5 minutes, and their pages are closed after 15 to free memory. **When you go back to a
  closed one, it loads again**, and that takes as long as loading that page always takes. You can change both times. Tabs with sound, a call or a download are not paused. A tab with unsaved text is
  paused like the others, but its page is not closed.
- Tabs in a sidebar that you can resize or make narrow, or along the top, pinned tabs, and all tabs back after a restart
- History, bookmarks with folders, and downloads that can be paused
- Asks for each site before it may use the camera, the microphone, your location, notifications or the clipboard
- Private windows
- Ad blocking with uBlock Origin Lite, which dash downloads when you turn it on ([how](docs/UBLOCK.md))
- Looks once a day for a new version, and installs it when you agree. You can turn that off ([how it works](docs/UPDATES.md))
- Finds an open tab by its name or site (Ctrl+Shift+A)
- Video shortcuts: one key shows the last ten seconds again, while another program stays in front. Off until you press "Start". Not tested with games
- Your companion holds the steps of a guide for you, one at a time
- A task manager (Shift+Esc) with the memory and processor use of each tab
- Finds out why a site does not load
- Brings bookmarks, history and open tabs from another browser
- Six themes, light and dark, and a companion that you can switch off

Off at first: saving passwords ([how it works](docs/VAULT.md)), and "Agent mode", an experiment with which other programs can use a
separate window of dash ([how](docs/AGENT.md)). Please leave both off for now.

## Install

**Already have dash?** In beta.2, press "Update now" when dash tells you about the new version. Or start the new setup. Your tabs, bookmarks, history, passwords and settings stay.
Text that you typed into a web page is not kept: send or save it first. A download that is not finished has to be started again; dash asks before.

**The portable beta.1 has a security fault:** a false Windows library in the same folder as `dash.exe` could run together with it. Please change to the newest version, in a new, empty folder.

You need Windows 10 or 11, 64 bit. Not sure which file to take? Take Setup. Both files are on the
[Releases](https://github.com/dashqqq/dash/releases) page. Each is about 10 MB, and dash then takes about 25 MB on the disk.

| File | What to do |
|---|---|
| `dash-0.1.0-beta.3-setup.exe` | Start it and press "Install". dash is then in the Start menu. It needs no administrator rights |
| `dash-0.1.0-beta.3-portable.zip` | Right-click it, choose "Extract All", and start `dash.exe` in the new folder |

**Setup and Portable share the same data.** Both keep tabs, history and settings in `%LOCALAPPDATA%\dash`. So you see the same tabs in
both, and deleting the data of one deletes it for the other.

dash needs **WebView2** from Microsoft to show pages. Almost every PC has it. If yours doesn't, Setup offers to get it from
Microsoft. With Portable, open [Microsoft's page](https://developer.microsoft.com/microsoft-edge/webview2/) and take the "Evergreen Bootstrapper".

### Step by step, with the warnings that you will probably see

dash is not signed for Windows, and few people have downloaded it. So your browser and Windows don't know it.

1. **Download the file.** Your browser may say that it "isn't commonly downloaded" or could be dangerous, and hold it back. If you got it from the page above,
   choose "Keep" in the list of downloads. **Don't start it yet.**
2. **Check it, if you like.** You can leave this out: see below.
3. **Start it.** Windows may show "Windows protected your PC". Click "More info", then "Run anyway".

**If your virus protection names a virus, stop**, and [report it](https://github.com/dashqqq/dash/issues). Don't turn the protection off.

### Check the file (optional)

This compares your file with the one that was published. Open PowerShell from the Start menu, and copy these lines one after the other:

```powershell
cd "$HOME\Downloads"
```
```powershell
$should = "df9e6c4b9afda5ae61f8935ac1bb5a993f9f2f6d9a0b50968469075d178b85b3"
```
```powershell
(Get-FileHash .\dash-0.1.0-beta.3-setup.exe -Algorithm SHA256).Hash -eq $should
```

| You see | It means |
|---|---|
| `True` | It is the same file |
| Red text, perhaps with `False` below it | PowerShell did not find the file, so nothing was compared. It may have another name, such as `…setup (1).exe`, be in another folder, or still be held back by the browser |
| Only `False` | It is another file. Delete it, and don't start it |

For the portable zip, use its name in the last line and this number in the second:
`04ab995b60f4f3d6287ac1ed82bdfa0b641e942b904bdd1d66f73cb5c90506ac`

The file `SHA256SUMS.txt` beside the downloads has the same numbers. This check finds a broken or exchanged download. It does not
prove who made the file.

### Update

- **Setup:** dash says when there is a new version. Press "Update now", and "Restart now" when it is ready. You can also start the new Setup yourself. It makes a safe copy of your data first, and
  brings the old version back if the new one doesn't start.
- **Portable:** dash says when there is a new version and opens the page. Close dash, extract the new zip into a new, empty folder, and delete the old one.
- **From beta.1:** it does not look for new versions yet. Get the newest setup once by hand.

Your tabs, history and settings stay.

### Remove

- **Setup:** Windows Settings, "Apps" (in Windows 11 "Installed apps"), dash, "Uninstall". It asks whether you want to keep your data.
- **Portable:** delete its folder. Your data stays in `%LOCALAPPDATA%\dash`. Delete that folder too if you want it gone, but not if you still
  use the installed dash.

### Without a window

`dash-0.1.0-beta.3-setup.exe --silent`, with `--folder=C:\some\folder`, `--desktop` or `--no-start-menu` if you like.
It ends with 0: installed, 1: failed, 2: dash is open, 3: installed, but WebView2 is missing.
`dash-uninstall.exe --silent` keeps your data; with `--delete-data` it deletes it.

## What is missing

- dash can't be the standard browser, and can't open files from your PC, such as a PDF.
- There is only one normal window. Ctrl+Shift+N opens a private one.
- You can't drop links or files on the tabs or the address bar.
- It doesn't share anything with your phone or another PC.
- It can't translate pages, and has no extensions.
- Netflix and other protected video have not been tested.

Known faults:

- dash warns about lost text only if the page itself asks. Send or save long texts before you close a tab or the window.
- After the warning about a file that is rarely downloaded, the next shortcut does nothing. If that was Ctrl+Shift+N, you are still in the normal window: press it again.
- Your companion's steps are gone when you close the window, and dash does not ask first.
- Portable version: after "Open its page" the new tab closed again a few times in our tests. If it happens, open the page of dash yourself.
- Movements can stutter while the PC is very busy.
- If a path has no drive letter, dash may still take it for a search and send it to the search engine.

The rest is in [docs/BETA-2.md](docs/BETA-2.md).

## Privacy

dash itself reports nothing to anyone: no account, no statistics, no reports. **But WebView2, which shows the pages, does send data to Microsoft**, such as
addresses of pages and files, to warn you of dangerous ones. What we know of, both what is sent and what is kept on your PC, is in [PRIVACY.md](PRIVACY.md).

## Measured

On one PC (Ryzen 5 5600X, 16 GB of memory, RTX 4060, Windows 11), 27 December 2026, with beta.1. Ad blocking off. All processes are counted, those of WebView2 too.
Your PC will give other numbers. Where two measurements differ, the worse one is here. Every number has its source in [docs/MEASURED.md](docs/MEASURED.md).

| | Middle value (lowest to highest) |
|---|---|
| Memory with 10 websites, all loaded | 1057 MB (1028 to 1062) |
| The same, 9 of them paused | 996 MB (964 to 998) |
| The same, 9 of them closed by dash, after 40 seconds | 319 MB (307 to 321) |
| Processor use, first minutes with 10 tabs | 0.35 % (0.24 to 0.37) |
| Processor use at rest, 9 tabs paused | 0.23 % (0.10 to 0.25) |
| Processor use at rest, 9 tabs closed by dash | 0.09 % (0.08 to 0.10) |
| Start with a new profile, files already in Windows' cache: window / small page is there | 0.29 s / 0.78 s (slowest 0.34 / 0.88) |
| Suggestions in the address bar with 50,000 pages in the history | 9 ms, slowest 12 ms |

**Where others are better:** on the same PC, Chrome and Edge showed the first page sooner and needed less processor time for a video.

**A test that dash has not passed yet:** 4 hours of opening, pausing and closing tabs, 5,994 in all, 30 December 2026. dash did not crash, but with beta.3 its memory grew from 90 MB in the first hour to
100 MB in the last. The last hour was about 5 % above the hour before. That is right at our limit of 5 %, and the test counts it as failed. beta.2 grew from 107 to 127 MB, 7 % in the last hour. The reason, found with beta.1: WebView2 keeps about 10 KB for every tab that was
opened and closed. A window with WebView2 alone, without dash, does the same. Starting dash again frees it.

## Report a problem

Open an [issue](https://github.com/dashqqq/dash/issues) here, or, if you know the person who gave you dash, tell them:

1. What you did, what happened, and what you expected
2. The version of dash: menu, Settings. It is at the left, or at the top right if the window is narrow
3. The version of Windows: Windows key and R, type `winver`, press Enter
4. A picture, if it helps. **Check first that nothing private is in it**

If it is about security, don't write it in an issue: everybody can read those. [SECURITY.md](SECURITY.md) says how to report it privately.

## Build and test it

You need Windows, the C++ tools of Visual Studio, and [Rust](https://rustup.rs) 1.100.1. `rustup` gets that version by itself, because
`rust-toolchain.toml` names it.

```
cargo run --release -p app      # builds and starts dash
cargo test                      # the unit tests
cargo clippy --all-targets -- -D warnings
cargo build --release           # also builds the tests of the finished program
target\release\bench            # lists them
target\release\bench keep       # runs one: sleeping loses nothing
```

`bench` starts dash with its own, empty profile and never touches yours. How dash is built inside: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Help

Reports of problems are the best help now, above all from PCs that are not like the one above. If you want to change code, please open an
[issue](https://github.com/dashqqq/dash/issues) first, so that nobody works for nothing. Whatever you give to dash is then under the same licence as dash.

## Who made it

dash is made by Akash Deep Baruah ([@dashqqq](https://github.com/dashqqq)). The code was written with an AI, Claude Code. A second, separate AI session reviewed and tested it, and it was tried by hand.

## Licence

Copyright 2026 Akash Deep Baruah. dash is under **MIT OR Apache-2.0**: you may choose [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE).
One file is Apache 2.0 only: `crates/ui/src/text_input.rs`, which is adapted from GPUI.

Work of other people keeps its own licence. What is in this repository is listed in [LICENSES-OF-OTHERS.md](LICENSES-OF-OTHERS.md), and the libraries inside `dash.exe` in
`THIRD-PARTY-NOTICES.txt` in the download.
