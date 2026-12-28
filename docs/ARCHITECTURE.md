# dash: architecture

How dash is built, December 2026.
Sources are listed at the end and cited as [S1], [S2] and so on.

## 1. The short version

dash is one native Rust program that draws its own interface with GPUI. It
places Microsoft's WebView2 (the engine inside Edge) in the window to show
pages. dash decides which tabs stay awake, which are paused, and which are
removed from memory.

Most of the memory a browser uses belongs to the page engine, not the
interface. A Rust interface saves little by itself. **Tab sleeping is where the
savings come from.** An awake tab in dash will cost about as much as in Edge.

## 2. Decisions

| Topic | Decision | Reason |
|---|---|---|
| Project license | MIT OR Apache-2.0 | Permissive, and the usual choice in Rust |
| Default tab layout | Vertical sidebar; horizontal also available | A choice of the project |
| Messaging sites | Ask per site whether to keep it awake | A choice of the project |
| Extensions | Only uBlock Origin Lite, downloaded when the user turns it on | A choice of the project |
| Engine binding | `webview2-com`, not `wry` | See section 4 |
| Page hosting | Windowed (child window), menus in separate popup windows | See section 5 |
| Settings, history, task manager | Native GPUI screens, not web pages | See section 9 |

## 3. Versions checked

From crates.io on 23 December 2026. All of these resolve together, with a
single copy of the `windows` crate.

| Crate | Version | License | Note |
|---|---|---|---|
| gpui, gpui_platform | 0.3.0 | Apache-2.0 | Pre-1.0. Pin exactly and upgrade both together |
| webview2-com | 0.39.1 | MIT | Needs `windows` 0.62 |
| windows | **0.62.2** | MIT OR Apache-2.0 | 0.101 exists, but GPUI and webview2-com need 0.62. Do not upgrade it alone |
| rusqlite | 0.44.0 | MIT | `bundled` feature, so SQLite is built in |
| tracing / -subscriber / -appender | 0.1.45 / 0.3.24 / 0.2.6 | MIT | |
| cargo-deny (tool) | 0.22.3 | MIT OR Apache-2.0 | Needs Rust 1.95 or newer |

Every licence in that set is permissive.

`gpui-component` 1.1.0 (Apache-2.0) offers ready-made controls. It is a large
dependency, so it is **not** included.

## 4. Layout of the code

```
app ──> ui ──────> agent, engine, markdown, movein, netcheck, storage, tabs, vault
 ├────> engine ──> speed, video
 ├────> storage ─> tabs
 ├────> video ───> speed
 └────> agent, tabs
setup  (separate program; installs and removes dash)
bench  (separate program; tests and measures dash from outside)
```

- **app**: startup, windows, message loop. Connects the other crates.
- **ui**: GPUI views and design tokens.
- **engine**: the `BrowserEngine` trait and its WebView2 implementation. The
  only crate that may use `webview2-com`.
- **tabs**: sleep rules as plain logic, with no UI or Windows code. It takes
  events and a clock, and returns commands. That makes it fully testable.
- **storage**: SQLite on its own thread.
- **speed**: fetches large files over several connections.
- **video**: finds and saves the pieces of a video.
- **vault**: passwords from another browser, encrypted by Windows.
- **movein**: reads bookmarks, history and tabs of other browsers.
- **netcheck**: finds out why a site does not load.
- **markdown**: turns a page into Markdown.
- **agent**: the bridge for "Agent mode".
- **update**: which version is newer, who signed it, and what the setup and dash tell each other. Used by `app`, `ui` and `setup`.
- **setup**: the installer and the uninstaller.
- **bench**: measurement tools.

**Why not wry?** It is built for app windows. We need the lower-level pieces:
suspend, memory targets, per-process information, download control, private
profiles and permission events. The `webview2-com` bindings contain these.

### The engine boundary (sketch)

```rust
trait BrowserEngine {
    fn execute(&self, command: EngineCommand);
}
// Results return as EngineEvent values: TitleChanged, AudioChanged,
// ContentArrived, SuspendFinished { ok }, PageCrashed, ...
```

Everything is "send a command, receive an event later". WebView2 works this way,
and it keeps the interface from waiting. Tests use a fake engine.

## 5. Showing menus above the page

**The problem.** In GPUI 0.3 on Windows, the window's own drawing sits *behind*
child windows [S1]. A page is a child window, so it will cover any menu GPUI
draws in the same window.

**The choice.** The page uses WebView2's *windowed* hosting, and each menu or
suggestion list is its own small window above the main one.

| Option | Result |
|---|---|
| **Windowed page + popup windows** (chosen) | Windows handles page input, focus and accessibility. Popups need care with focus and movement |
| Composition ("visual") hosting | We would forward all mouse, touch and pen input ourselves [S2]. It also needs GPUI changes, because GPUI already owns the window's lower drawing layer |
| GPUI's native-view feature | Designed for exactly this, but only macOS implements it in 0.3 [S1]. If Windows support arrives, we should switch |
| Hide the page while a menu is open | Visible flicker. Emergency fallback only |

GPUI gives partial help here [S1]:
- `WindowKind::AnchoredPopup` is rejected on Windows.
- `WindowKind::PopUp` works, but it is always on top of *all* apps and has no
  owner window. dash sets the owner and clears "always on top" itself.
- A popup can open without taking focus, which address suggestions need, since
  typing must continue in the address bar.

## 6. Threads

| Thread | Work |
|---|---|
| UI thread (STA) | GPUI, all WebView2 calls, tab state machine |
| Storage thread | All SQLite reads and writes |
| Worker threads | Icon decoding, bookmark import, and other slow work |

WebView2 must be created and called on one UI thread with a message loop [S3].
GPUI's Windows loop is a standard one and initialises the thread as STA, so they share it.

Two WebView2 rules shape the code:
- Never open a dialog or nested loop inside a WebView2 event handler [S3]. Queue
  the work instead.
- In windowed hosting, the shortcut-key event **blocks the browser process**
  until we answer [S4]. The handler only marks the key as handled and queues it.

**Commands run outside GPUI updates.** WebView2 and Win32 calls can send messages
straight back to GPUI's window code. If that happened during a GPUI update, dash
would crash. So views only queue an `Action`, and the app runs it afterwards.

## 7. Processes and environment

- One WebView2 environment, one user data folder, one browser process group [S5].
- A tab is not the same as a process. Several tabs can share a renderer, and one
  tab can use several because of site isolation [S5][S6]. The task manager must
  therefore show shared memory honestly and not invent exact per-tab numbers.
- Private windows use an InPrivate profile in the **same** environment [S7].

## 8. Tab sleeping

```
Active ──leave tab──> Background ──5 min──> Suspended ──15 min or──> Discarded
  ^                       │                     │      low memory        │
  └───────click───────────┴────────click────────┴──────click: reload─────┘
```

Suspend after 5 minutes and discard after 15 by default. Both times are chosen
separately in the menu, or set to never, and count from leaving the tab. There
are no presets: two plain settings say more. "Discard" is called "unload" in the
interface and the code.

**Low memory:** when less than a tenth of the RAM, or of what Windows can promise
to programs, is free, tabs left for 30 seconds are suspended and then unloaded
one every 2 seconds, the longest unused first. The table below still applies.

**Memory limit:** the user sets how much memory all of dash may use, or leaves it on
automatic, which is a quarter of the RAM but at least 1 and at most 8 GB. While background
tabs are loaded, dash measures itself every 30 seconds. Above the limit it unloads one tab,
the longest unused, waits 25 seconds until Windows has the memory back, and measures again.
Tabs that were left under 30 seconds ago wait, and the table below comes first. If nothing
more can go, Settings names each tab in the way and the reason (`Tabs::held`).

**Games:** every two seconds the app looks whether another program fills a whole screen
(`app/src/games.rs`). It only asks Windows for the position and style of the window in front,
and for the program's name in the list of processes. It never opens, hooks or reads the
other program. From the second look on, all tabs that may be unloaded are, at most three at
a time. The companion, the glow and all movement stop, and downloads in the queue wait.
Running downloads, sound and calls go on. Afterwards everything moves again, but unloaded
tabs stay unloaded until they are opened, because loading them all would disturb more than
it helps. The user can name programs that are no games.

### Proposed change: do not combine "Low memory" with suspend

An obvious plan would be to set the memory target to Low in the background and then suspend.
Microsoft says an app should use *either* suspend/resume *or* the low/normal
switch, and that mixing them is "not advisable" [S8]. Suspend already sets Low
by itself, and Resume sets Normal.

So dash does this:
- **Background:** hide the page. WebView2 already throttles hidden pages and
  drops some caches [S4].
- **Suspended:** call `TrySuspend`, which applies Low for us.
- **Low by itself:** only for tabs that must stay awake, such as a messaging
  site you chose to keep running.

Low and suspend were measured separately, not combined. Neither won every
time: Low saved more on a light page, suspend on a heavy one. Suspend also stops
the page's scripts, so dash suspends. The large, dependable saving came
from closing the page, so discarding carries the memory target.

### What protects a tab

| Condition | Suspend? | Discard? | How we know |
|---|---|---|---|
| Playing audio, or stopped under 1 min ago | No | No | `IsDocumentPlayingAudio` |
| Camera or microphone used since the page loaded | No | No | See below |
| Open call connection, even without sound | No | No | Looked for before suspending |
| Screen sharing | No | No | `ScreenCaptureStarting` |
| Downloading | No | No | Download events |
| Pinned, or on the never-sleep list | No | No | Our own data |
| DevTools opened from dash | No | No | Our own data, and the engine's process list |
| Active tab, even in a minimised window | No | No | Our own data |
| Unsaved form input, or cannot tell | Yes | No | See below |
| Can still reach its opener, or was opened such a tab | Yes | No | `window.opener` |
| PDF | Yes | No | Content type |
| Engine refused to suspend | Retry later | No | `TrySuspend` result |

Several rows follow Chromium's own rules, which also protect recently audible
tabs, PDFs, DevTools, pinned tabs, capture and form edits [S9].

**The last row is only a weak safety net.** Edge refuses to sleep a page for
reasons we cannot see [S10], so a tab must be suspended *successfully* before it
can be discarded. But a test found that WebView2 happily suspends a page with a
live camera, an open call or a running download. dash must notice those itself.

**Permissions.** dash asks per site about camera, microphone, location, notifications
and reading the clipboard: allow once, always, or block. "Once" ends when the page is
replaced. dash stores the answers itself and tells WebView2 not to. The engine then asks
dash each time a page, or a frame in it, wants something, so a saved permission alone keeps nothing awake. From the first use until
the page is replaced, dash treats the device as in use, because there is no event
for "stopped". Answers that an older profile saved in the engine are moved.

**Unsaved forms.** Just before suspending, while the page can still run, dash
runs a small read-only check in each frame for edited fields. A suspended page
cannot change, so the answer stays valid. An error, a timeout or an unreachable
frame counts as "cannot tell".

A small script (`watch.js`) notes which fields the user edits. It answers only yes
or no, never with the text, and only to an event name that pages cannot guess.
Search boxes, empty fields and fields back at their original value do not count.
Editors that keep the text out of dash's sight do. Where the script did not run,
the engine's own count of input decides, and any input counts.

Just before a discard, dash also runs the page's own "Leave this page?" code. If
it would ask, or does not answer, the page stays. The page could lie, but it
would only affect its own tab.

### What a discard loses

- WebView2 has no call to save and restore a tab's back/forward list. dash keeps
  its own list of addresses, so Back and Forward still work, but as fresh loads.
- `sessionStorage` and anything held only in the page's memory are lost.
- Scroll position is restored on a best-effort basis.

### Rules for asking a page

- Use developer-tools commands, never `ExecuteScript` on the page itself. That
  counts as a click by the user and would let the page open windows.
- A page cannot be asked once a link has started to replace it. The scroll
  position of the visible page is therefore noted every 2 seconds.
- `Close()` skips the page's "Leave this page?" question. dash sends `Page.close`
  first, shows the tab if the page asks, and closes a page that is stuck after 5
  seconds.
- Closing the window must not close pages one by one, or Cancel would come too
  late for the first ones. dash asks all pages without closing any, then shows one
  question of its own.
- Empty a suspended page before closing its view, or WebView2 may crash (R22).

### Events for other parts of dash

`BrowserWindow` emits `BrowserEvent`: tab slept or woke, audio started or stopped,
download started or finished. They carry a tab number and nothing about the page. The companion (`crates/ui/src/companion`) is driven
by these events. Its mind has no timer of its own: after each step it says when it wants the
next one, and nobody asks while it cannot be seen.

### Colors of a video

The light around a playing video needs its average colors. `engine/webview2/glow.rs`
gets them with developer-tools commands on the main page, which do not count as a
click by the user:

- A small script runs in an isolated world, which the page cannot see. It reports when
  a large video starts or stops playing in view.
- dash asks for three colors about every 1.5 seconds, only while that tab is selected
  and dash has the focus, and not in fullscreen.
- Only three valid colors are accepted. A video that cannot be read is not tried again.
- Frames from other sites are left alone, because their objects crash.

### Messaging sites

WebView2 does not implement push notifications [S12]. A site can notify you only
while its tab is open and awake. When you allow notifications for a site, dash
asks whether to keep it awake, and says that this uses more memory.

## 9. Security

`bench hostile` and `bench attacks` try to break these rules.

- Web tabs run with web messaging and host objects **off**. Websites have no
  channel into dash. The video script in its isolated world has one function, which can
  only say "plays" or "stopped" and is not visible to the page.
- Settings, history, downloads and the task manager are native GPUI screens. No
  privileged web page exists, so no channel to one has to be guarded.
- dash asks the engine only for http, https, `about:blank` and web `blob:` addresses
  (`engine::may_open`), because the engine trusts what dash asks for.
- dash.exe and the installer take Windows' files only from Windows' folder.
- Sandbox, site isolation and SmartScreen stay on. No weakening flags. Release
  builds clear inherited `WEBVIEW2_*` environment variables, which could
  otherwise add flags.
- Certificate errors show dash's own page. The way on leads only through the engine's
  warning page, which the user has to ask for.
- The lock appears only after content from that server has arrived, never while
  loading or on an error page. A host with a certificate warning gets no lock until
  dash restarts.
- WebView2 has no popup blocker, so dash refuses windows the user did not ask for.
- Opening another app, or running a downloaded file, always asks first.
- dash never asks for administrator rights, and warns if it was started with them,
  following Microsoft's advice [S13].
- Passwords: WebView2's own password saving is off by default [S12]. A setting turns it on
  and says where they are kept. dash stores nothing itself.
- An imported bookmark file is read as text. Only web addresses are taken over, so a
  bookmark can never run a script.

**The end of the Windows session.** Windows asks each window and wants an answer at once.
If pages are open, dash first says no and gives a reason, which Windows shows. Then it asks
its pages. If nothing would be lost it closes, otherwise it shows its question. Windows can
still end dash when the user chooses "Shut down anyway".

## 10. Storage

One SQLite database in WAL mode: history, bookmarks, downloads, settings, permissions,
session. Requests go through a channel, and no UI code touches the database.

**History** holds addresses, titles and times of web pages, never their content or
what was typed into a form. A site that puts a search into its address does show it
there. Deleted entries are overwritten with zeros, and "everything" also deletes the
copies made before upgrades and the web cache. WebView2 keeps a history of its own that
cannot be turned off, so every deletion in dash also clears that one completely.

**Icons** of sites in the history are kept for the new tab page, as the page engine gave them,
and only up to 64 KB each. They are deleted with the last page of their site. dash never
fetches an icon itself.

**Searching** reads all entries, 18 ms for 50,000. The file is mapped into memory for
that. A question that a newer one has replaced is skipped.

**Downloads.** WebView2 begins every transfer, dash keeps the list. WebView2 has no queue, so
dash pauses what is over the limit as soon as it starts. A download belongs to the page
that began it, so a closed tab stays alive, hidden and empty, until its download ends.
Programs and other risky files stay in WebView2's own list as well, because only that
list can show the safety question.

**Session restore.** Chromium appends small changes to a file and trusts only a
file with a complete starting state [S14]. dash gets the same safety from SQLite
transactions. Changes are saved in batches about a second apart, along with a
"closed cleanly" marker. Restored tabs start as Discarded, so 50 tabs cost
little until clicked. After two crashes in a row during restore, dash asks
before restoring.

**Private windows** use an InPrivate profile in the same environment, and never send
anything to storage. If the engine does not confirm private mode, the page is not
opened. They show no history, bookmarks or suggestions from them, and keep no permission
answers. Their downloads are listed only while the window is open; the files stay.
`bench private` searches every file of the profile for text from a private window. That
does not cover the Windows page file, crash reports or the DNS memory of Windows.

**Logs** are local, rotated, and never contain full addresses or page content.

**The place of the window** (`app/src/place.rs`, setting `window-place`). A quarter of a second
after a movement, dash notes the place from the corner of its screen, the size without the scale,
the name and size of the screen, and whether it was maximized. Minimized and full-screen windows
note nothing, so the state before counts. At the start it opens exactly there if all of it can be
seen. If its screen is gone or smaller, it opens in the middle of the main one; if only a bar is in
the way, it moves aside. Without a note it is 1200 x 800, or as large as fits. Private windows and
the one for an agent neither read nor write it. `bench place` checks this.

**A short trouble with a file.** If the engine cannot get at a file for a moment, a download goes on
by itself, up to three times. One that is paused or waits in the queue just goes on waiting.
WebView2 says that it can resume after such a trouble. But it then fetches everything again under
another name and never finishes (seen with version 159). So dash cancels that transfer and asks
for the file again, in the same row. Whatever was interrupted is called complete only if the
length on the disk is right. The log has the reason and the number of tries, never a name or an
address. `bench downloads` holds files on purpose; `DASH_ROUNDS=50` runs only that, longer.

**Large files (Smart Speed).** `crates/speed` knows nothing about dash: it fetches one address over
several connections (HTTP/1.1 and HTTP/2, with WinHTTP, so certificates and proxy are those of
Windows), writes the pieces in place and notes what is safely on the disk. `engine/faster.rs` takes a
download over from WebView2 if it is a document of 8 MB or more that the site can send in pieces
and that has a version mark. Until dash has it, WebView2 goes on; if dash cannot, WebView2 does it
alone. Not in it: HTTP/3, other servers of the same file, and downloads that begin with a sent form
(dash cannot see that; a web page in place of the file is refused, and WebView2 goes on).
A call (microphone, camera or shared screen in use), sound and games get the line first. A call that
only listens counts as sound. One that sends only data is not noticed.

**Save this video.** See [SAVE-VIDEO.md](SAVE-VIDEO.md).

## 11. Ad blocking

uBlock Origin Lite does the work, inside WebView2. See [UBLOCK.md](UBLOCK.md). dash itself
looks at no requests. Edge's built-in tracking prevention is also always on, at
"balanced" [S12].

## 12. Measuring

Rules, so that the numbers are fair:
- Count every process in the tree, including all `msedgewebview2.exe`.
- Report **private working set** (RAM now) and **private committed memory**
  (everything reserved). Low-memory mode can push memory to disk [S8], which
  improves the first number without freeing anything. Showing one would mislead.
- Same tabs, fresh profiles, median of 5 runs, runs interleaved between browsers.
- Report the sleeping result twice: all suspended, and all discarded.
- Record browser versions, free RAM and what else was running.
- Never close your own browser windows. The script stops only what it started.

**Expectation:** against Chrome with Memory Saver *on*, dash may show little
advantage, since Chrome then discards tabs too.

## Sources

- [S1] GPUI 0.3.0 source: `gpui_renderer_d3d11` (`CreateTargetForHwnd(hwnd, false)`),
  `gpui_platform_windows/src/window.rs`, `gpui/src/platform.rs`. https://github.com/zed-industries/gpui
- [S2] https://learn.microsoft.com/microsoft-edge/webview2/concepts/windowed-vs-visual-hosting
- [S3] https://learn.microsoft.com/microsoft-edge/webview2/concepts/threading-model
- [S4] https://learn.microsoft.com/microsoft-edge/webview2/reference/win32/icorewebview2controller
- [S5] https://learn.microsoft.com/microsoft-edge/webview2/concepts/process-model
- [S6] https://chromium.googlesource.com/chromium/src/+/main/docs/process_model_and_site_isolation.md
- [S7] https://learn.microsoft.com/microsoft-edge/webview2/concepts/multi-profile-support
- [S8] https://learn.microsoft.com/microsoft-edge/webview2/reference/win32/icorewebview2_19
  and https://learn.microsoft.com/microsoft-edge/webview2/reference/win32/icorewebview2_3
- [S9] Chromium `chrome/browser/performance_manager/policies/discard_eligibility_policy.cc`
- [S10] Edge Sleeping Tabs FAQ (2020, may be dated):
  https://techcommunity.microsoft.com/t5/articles/sleeping-tabs-faq/m-p/1705434
- [S11] https://learn.microsoft.com/microsoft-edge/webview2/reference/win32/icorewebview2permissionrequestedeventargs3
- [S12] https://learn.microsoft.com/microsoft-edge/webview2/concepts/browser-features
- [S13] https://learn.microsoft.com/microsoft-edge/webview2/concepts/security
- [S14] Chromium `components/sessions/core/command_storage_backend.h`
- [S15] https://learn.microsoft.com/microsoft-edge/webview2/reference/win32/icorewebview2_22
