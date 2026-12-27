# Updates: design only

**Nothing of this is built.** dash 0.1 never looks for updates. It would need a
server and a signing key.

## The aim

Tell the user about a new version within a day or so, and install it only when they agree.
A stolen server must not be enough to give anyone a false version.

## How it would work

1. At most once a day, and only if the user allowed it on the first start, dash fetches one
   small file over HTTPS from one fixed address. The request has no cookies, no number that
   identifies the PC, and no version.
2. The file names the newest version, its size, its SHA-256 and a date. It is signed with
   Ed25519. The public key is built into dash.
3. dash checks the signature, that the version is **newer** than its own, and that the date
   is not older than the last file it saw. This stops someone from offering an old, unsafe
   version again.
4. dash shows a quiet line in the main menu: "dash 0.2 is available". It never opens a
   window of its own.
5. If the user agrees, dash downloads the installer, checks size and hash, and starts it
   after the usual questions about open pages.
6. The installer copies the new version into a folder next to the old one and then switches
   over. If the new version does not start, the old one is still there.

The portable version only shows the line and opens the download page.

## Keys

- Two keys: one in daily use, one kept offline. dash trusts both. If the first is stolen,
  the second signs a version that no longer trusts it.
- Signing happens on a PC that is not the web server.
- A code-signing certificate for Windows is a separate thing. It stops the "unknown
  publisher" warning, costs money and needs proof of identity.

## Also needed

- uBlock Origin Lite: a new version of dash can name a newer file and hash.
- WebView2 updates itself. dash has nothing to do there.

## Libraries

`velopack` and `self_update` exist. Both bring more than this needs, so the plan above comes
first, with `ed25519-dalek`, and Windows' own `WinHTTP` for the download.

## Known drawbacks

- If the files are on GitHub Releases, GitHub sees every request.
- So the check for updates would be off until the user turns it on.
