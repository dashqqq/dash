# Changes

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
