# Changes

## 0.1.0-beta.4 (1 January 2027)

Already have dash? Press "Update now" in dash, or start the new setup. Everything stays.

It failed the 4-hour memory test twice and is published as an exception: see [docs/MEASURED.md](docs/MEASURED.md).

- **Themes in a gallery:** try one, keep it or go back. Ten new ones in pixels: Gothic Midnight, Berry Post, After Hours, Neon Circuit, Sakura Station, Meadow Mail, Frostline, Orbit, Lagoon and Velvet Library. Each has a small scene in the sidebar, too. Your theme stays as it is. With the keyboard, arrow keys go from theme to theme, and small windows show two in a row
- **Your companion sits on something different in each theme,** and is glad when you finish your steps. You choose how lively it is: usual, quiet or off
- **Give to your companion** also works with a right click on a picture among the selected steps, and joins a warning box to its step
- Closing a window with unfinished steps asks once

### Fixed

- After the warning about a file that is not commonly downloaded, the next shortcut was lost. With Ctrl+Shift+N no private window opened
- Ctrl+F with a word that was selected by a double click jumped to another place with the same word, often to the end of the page. It stays at the selected one now
- "Show the safety warning" closed the warning if it was open already
- When dash started with the settings: the name of the companion was missing, and "Moving in" went on looking for other browsers until it was pressed again
- With the keyboard, a theme below the edge of the window was reached but not shown

## 0.1.0-beta.3 (30 December 2026)

Already have dash? Press "Update now" in dash, or start the new setup. Everything stays.

- **Video shortcuts:** one key shows the last ten seconds again and pauses, another one plays or pauses, also while another program is in front. Menu, Page tools. dash takes the keys only after "Start", and gives them back at "Stop" or when the tab closes. Not for live streams, protected videos and private windows
- **Give to your companion:** select the steps of a guide, right-click, and your companion holds them, one at a time. They are never saved, and gone when dash closes
- **Find a tab** by its name or site, with Ctrl+Shift+A. Looking wakes no tab
- **Ctrl+F** looks for the words that you have selected
- **What's new** is shown once after an update, and stays in the menu
- The setup says where dash is, and offers to update or to move it

### Fixed

- **Privacy:** when a private window asked about a file that is not commonly downloaded, the list it showed could name downloads of normal windows
- After waking a sleeping tab, the first click on the cross or the three dots could do nothing
- Tabs in the sidebar changed places under the pointer. Now they wait until it rests elsewhere, and a mark shows that the list goes on
- A download showed 0 % before its size was known
- A path among other words in the address bar was searched for on the web
- In the portable dash the notice of a new version stayed after "Open its page"
- Headings in dash's menus had no name for screen readers

## 0.1.0-beta.2 (29 December 2026)

Already have dash? Just start the new setup. Everything stays.

- **Updates:** dash looks on its page at GitHub for a new version, at most once a day, says so, and installs it when you agree. Every update is signed; dash refuses unsigned, changed and older ones. You can turn it off
- **The setup updates with one button.** It closes dash the normal way, makes a safe copy of your data first, and brings the old version back if the new one doesn't start
- **Moving in:** if Chrome, Edge or Opera is still open, dash says so, and offers to try again or to bring the rest without the open tabs. It always says what came and what did not. The step can be skipped
- The first steps ask about ad blocking
- **The sidebar** can be resized at its edge, and be narrow with icons only: its button, or Ctrl+Shift+B
- The video glow follows only a video that you really watch, not previews, ads or tiny ones, and changes softly
- Web pages from last time, and links, come about a tenth of a second sooner

### Fixed

- **Security, in dash.exe of beta.1:** a false Windows library in the same folder could run together with dash, for example one that a page had put into Downloads beside the portable dash.exe. dash and the setup now load only what Windows itself protects until it is told to take libraries from its own folder alone
- A tab stayed open when its page crashed while it was being closed
- After "Use the graphics card for websites" the new dash kept handles of the old one
- The companion was sometimes startled when the pointer only left the window
- "Memory and games" in Settings moved a second time after it was open

## 0.1.0-beta.1 (27 December 2026)

The first public test version.

- The path of a file in the address bar stays on the PC: no search, no suggestions
- "Save as" shows only dash's own list of downloads, and saved pages are in it
- A link to another program always asks first and says what kind of program it is
- A setup window in dash's look: install, options, progress, cancel, update and remove. It gets WebView2 from Microsoft if that is missing
- The uninstaller asks whether your data goes as well
- The version is in Settings

## 0.1.0-rc.1 (24 December 2026)

The first version meant for others to try.

- Tabs in a sidebar or along the top; pin, mute, move, reopen, restore after a restart
- Background tabs sleep, and later free their memory
- History, bookmarks with import and export, downloads with pausing and a queue
- Permission questions per site, and a page to review them
- Private windows
- Ad blocking with uBlock Origin Lite, if the user adds it
- Settings, task manager, complete keyboard use, high contrast
- dash's own pages for missing connections, unknown sites, bad certificates and crashes
- A warning before Windows shuts down while a page holds unsaved text
- A cat, and a glow around playing videos

### Fixed on the way here

- dash could stop reacting to pages when Windows interrupted a window update.
- A lone press of Alt could stop all pages until the next key or click.
- WebView2 could crash when a sleeping page was closed.
- After a power cut, part of a download looked like the whole file. It is now called
  "….unfinished", but only if dash is certain that it is its own part. Any other file is
  left as it is, and the list of downloads says so.
- dash redrew itself at every screen refresh, even when nothing changed.
