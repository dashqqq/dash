# Ad blocking with uBlock Origin Lite

dash does not contain uBlock Origin Lite. When the user clicks "Turn on" in Settings, dash
downloads the official file; without a click it downloads nothing. The user can also
choose the file. dash accepts exactly this file and nothing else:

| | |
|---|---|
| Version | 2026.1223.54 |
| File | `uBOLite_2026.1223.54.edge.zip` |
| From | https://github.com/uBlockOrigin/uBOL-home/releases/tag/2026.1223.54 |
| SHA-256 | `aafc18859c7945eb4d1c93d6833c2e8f97a9328867b6dc0105eff4cd9235bef7` |
| Licence | GPL-3.0. It contains CodeMirror, csstree and the Inter font, and filter lists that have their own licences |

## How it works in dash

- **Off by default.** YouTube and ordinary sites did not break in the tests below, but
  the file is not included and only a few sites were tried.
- The download uses WinHTTP: no cookies, no sign-in, and no way from https to http.
- dash checks the hash, unpacks the file into the profile (`ublock-origin-lite`) and
  hands it to WebView2. WebView2's extension support is switched on for this. No page and
  no other program part can add an extension, and dash adds only this one.
- Switches: everywhere (Settings), and per site (shield in the toolbar). dash shows
  whether blocking is on, off, working or failed.
- Private windows do not use it.
- It does not update itself in WebView2. A newer version needs a new hash in dash
  (`crates/ui/src/blocker.rs`). Its lists grow old meanwhile.

## Why it is not included

dash is MIT or Apache-2.0. Putting a GPL-3.0 file next to it in the installer is probably
"mere aggregation", but the GPL then asks for its text and an offer of the source, and
each filter list has terms of its own. So dash does not include it. It downloads it from the
official page for the user, and says before the click where it comes from and under which
licence.

## Tested

- `bench blocking` (needs `DASH_TEST_BLOCKER`, the path of the file): wrong file refused,
  checks of both switches, restarts and a private window, and "Turn on" with a server that
  does not answer, one that sends something else, and one that sends the release.
- "Turn on" from the official page, once, on 24 December 2026.
- By eye on CNN and BBC: the ad banners were gone and the layout was fine. YouTube played
  with blocking on and off. Whether its video ads are removed is **not proven**.
