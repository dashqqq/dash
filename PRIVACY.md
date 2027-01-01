# Privacy

**dash itself reports nothing about you.** It has no telemetry and no account. It makes a
network connection of its own only to look for a new version of dash once a day, which you can
turn off, to fetch a large file or a video that you download, when you click "Why won't it
load?", when you turn on ad blocking, and for the window of "Agent mode" (see below). **But Microsoft WebView2, which shows the pages, does
send data to Microsoft, including addresses of pages you open.** It starts with the first page.
While only dash's own pages are open, such as a new tab, it does not run and sends nothing.

## What leaves your PC

This is what we know of, from Microsoft's documents and from our own tests.

| To | What | Why |
|---|---|---|
| GitHub | A question for the list of dash's versions, at most once a day | To tell you about a new version. Off in Settings, "Start and updates" |
| The sites you open | What any browser sends | To show the page and its icon |
| Your search engine | What you type into the address bar and send with Enter | Only if it is not an address. Nothing is sent while you type |
| Microsoft | Addresses of pages you open (Microsoft says: not those of the most visited sites), and the address, name and fingerprint of files you download, with a number that identifies your device | SmartScreen warns about dangerous ones. dash keeps it on, also in private windows |
| Microsoft | Required reports about WebView2 | Always. Neither Windows nor dash has a switch for them |
| Microsoft | Optional reports, and crash reports, which can contain parts of what was in memory | Follow "Diagnostic data" in Windows Settings. WebView2 would let dash keep crash reports from Microsoft; dash does not do that yet |
| Microsoft | A number that identifies the installation, and the versions of Windows and WebView2 | WebView2 fetches its configuration and updates of its parts |
| Your DNS provider | Names of the sites you open | To find their servers. If it is a known one such as Google or Cloudflare, WebView2 asks it over an encrypted connection |

### New versions of dash

At most once a day, dash asks its page at GitHub (`api.github.com`) which versions there are. If
there is a newer one, it fetches a small signed file that says what is new. Only when you click
"Update now", it fetches the setup (`github.com`, which passes the download on to
`release-assets.githubusercontent.com`).

- GitHub sees your IP address, as every website does, and that somebody asks for dash. dash
  sends no cookies, no number, no version of yours and nothing else about you or your PC.
- dash tells you about this in its first steps, or after the update from an older version, before it looks for the first time.
- To turn it off: Settings, "Start and updates", "Look for new versions". "Check now" there
  works in both cases.
- dash starts a setup only if it is signed with the key of dash's maker, and is newer.

### Downloads that dash fetches itself

WebView2 begins every download. If the file has 8 MB or more and is not a program, dash asks the
**same site** for it again and fetches it with several connections, which is often faster and
can go on after a break. "Save this video" fetches the pieces of a video in the same way, from
the addresses that the page itself gave to its player.

- The site sees what it would see from the page: your IP address, the name of the browser,
  that you come from one of its own pages (not which one, and never another site), and the cookies that it set itself. dash takes
  them from WebView2 when they are needed, and never saves them.
- dash uses the proxy that is set in Windows. If a certificate is not valid, it stops.
- Afterwards Windows' own virus protection looks at the file, and dash marks it as coming from
  the internet. Programs are always left to WebView2, so that SmartScreen can check them.
- dash itself tells nobody else about a download. But SmartScreen can report it to Microsoft, as the table
  above says, and Windows' virus protection can send files to Microsoft, as you set it in Windows Security.

### "Why won't it load?"

Only when you click it, dash looks at the way to the site of that tab itself:

| To | What | Why |
|---|---|---|
| Your router | One echo request ("ping") | Does it answer? |
| Your DNS provider | The name of the site, without the encryption that WebView2 may use | Is the site known? |
| Microsoft | A request for the test page that Windows also uses, `www.msftconnecttest.com`, without anything about the site | Does the internet work? |
| The site | One connection, and one request for its front page, without cookies | Does it answer, and is its certificate valid? |
| Cloudflare (1.1.1.1) | The name of the site | Only after you click "Ask it" |

The result stays in the window. "Copy details" puts it on the clipboard: it has the name of the
site, and addresses inside your network.

### Passwords from another browser

Off at first. If you turn it on and choose an export file, dash keeps those passwords in the
file `logins`, encrypted by Windows for your account. Nothing of it leaves your PC, except when
you click the key and dash fills one in on its site. Programs that run under your account could
decrypt it.

### Turning on ad blocking

Only when you click "Turn on" in Settings, or "Next" in the first steps while "Yes, block them"
is chosen, dash downloads uBlock Origin Lite from its official page on
GitHub (`github.com`, which passes the download on to `release-assets.githubusercontent.com`).
GitHub sees your IP address and which file it is, as with any download. dash sends no cookies
and nothing about you. It does this once, and does not look for newer lists.

### Agent mode

Off at first, and experimental. If you turn it on and open its window, a program that you connect, such as
Claude Code, can read and use the pages in that window. Where it sends them is up to that program and its
maker. The window has an empty profile of its own, which is deleted when it closes, and shows the program
nothing of your tabs, history or passwords. Its connections go through dash, which looks at where they lead,
and not into what goes over https.

## What is kept on your PC

In `%LOCALAPPDATA%\dash\prototype`:

- **`dash.db`**: history (addresses, titles, times, and the icons of its sites), bookmarks, the list of downloads, open
  tabs, permissions and settings, among them where the window was and what Windows calls that
  screen. Not the content of pages. Words you search for are part of
  the address of the results, so they are in the history.
- **`engine`**: what WebView2 keeps: cookies, data of sites, its cache and a history of its
  own. If you turn it on, also passwords and form entries. Both are off at first.
- **`downloads`**: for each unfinished large file, which parts of it are on the disk. The file
  goes away when the download is complete or removed. The list in `dash.db` also has the page
  where such a download began, to find a new link if the old one runs out.
- For sites where you downloaded large files, `dash.db` has the number of connections that
  worked best. It goes with the history of that site, or after 30 days.
- **`logs`**: technical messages, without addresses or page content.
- **`dash.copy.db`**: a safe copy of bookmarks, open tabs and settings, not more than about a minute old. If `dash.db` is
  damaged, dash takes them from there and says so. It never has anything from a private window.
- Beside it, `prototype.update`: before an update, the setup makes a safe copy of all your data and
  of the old version. If the new one doesn't start, they come back. dash deletes them after 7 days.
- Copies of `dash.db` from before an upgrade, and damaged ones that were set aside.

Apart from `logins`, the files are not encrypted by dash. Anyone who can use your Windows account can read them.

### Moving in

When you open "Choose your browser" or Settings, "Moving in", dash looks which other browsers
you have and how their profiles are called. Only when you click one, it copies that profile's
history for a moment into its own folder, reads it together with the bookmarks, the search and
the open tabs, and deletes the copy. It never opens files with passwords or cookies, and never
writes to the other browser. Nothing of it leaves your PC.

dash remembers which visits and bookmarks came this way, so that you can undo it. Deleting
history deletes that too.

## Deleting

- Settings, "Delete browsing data": cookies, cache, form entries and passwords.
- History, "Delete…": a page, a site, a time range or everything. Everything also deletes
  the copies from before upgrades and damaged files. Every deletion also writes the safe copy
  anew, without what was deleted, and removes the copy from before an update. Each deletion clears WebView2's own history completely.
- To delete all of it, close dash and delete the folder.

## Private windows

They use a separate profile that WebView2 keeps in memory. dash writes no history, tabs or
downloads from them, and uses only their own cookies. While a download runs there, dash keeps a small note of its folder, without
the name of the file or the site. The note goes when the download ends. Files you download stay. This does **not** hide you from sites, your
employer, your internet provider or Microsoft's SmartScreen. Windows itself may keep traces, for example in its page
file, in crash reports or in its list of looked-up site names.
