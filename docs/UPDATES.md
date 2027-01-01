# Updates

Built in 0.1.0-beta.2. Code: `crates/update` (the rules), `crates/ui/src/updates.rs` (looking and
fetching), `crates/setup/src/careful.rs` (replacing dash). Tests: `bench updates`, `bench upgrade`.

## What happens

Tried with the real files on one PC: from beta.2 to beta.3, on 30 December 2026. Everything was kept.

1. At most once a day dash asks GitHub for the list of releases of `dashqqq/dash`. No cookies, no
   version, nothing about the user. Off in Settings. Nobody is asked before dash has said that it does this.
2. If one is newer, dash fetches `dash-X-update.txt` from it: version, size and SHA-256 of the
   setup, up to three lines about what is new, and a signature.
3. dash checks the signature, and that the version is newer than its own. Anything else is refused.
4. A small notice says what is new: "Update now" or "Later" (quiet for 3 days). It never comes
   during a game, a call, full screen or a video.
5. "Update now" fetches the setup in the background and checks size and SHA-256. After "Restart
   now" dash closes the normal way, checks everything once more and starts the setup.
6. The setup makes a safe copy of the data and the old program, puts in the new one and watches its
   first start. If that fails, the old version and the old data come back. The copies go after 7 days.

The portable version only tells, and opens the page.

## The signature

ECDSA with the curve P-256 and SHA-256, checked by Windows itself, so no extra library. The public
halves of the keys are in `crates/update/trusted-keys.txt` and become part of dash. A stolen
GitHub account is not enough to give anyone a false version: the thief would also need the key.

A line that begins with `test` is the test key. A build with it says so in Settings, and
`scripts/check-package.ps1` refuses such a package.

## The keys

There are two, one for every day and one for emergencies. `scripts/update-key.ps1` makes them. The secret half is only in the
memory of that window and in a file locked with a password, never in the key store of Windows. **If both are lost, dash can never
update itself again**, and everybody has to fetch the setup by hand.

## For each release

1. Build and check the package.
2. Sign the setup. The script asks for one to three lines about what is new, and then for the password:

   ```
   powershell -ExecutionPolicy Bypass -File scripts\update-key.ps1 sign -Key C:\folder\dash-key.pfx -Setup target\package\dash-X-setup.exe
   ```

3. Put the setup, the zip, INSTALL.txt, SHA256SUMS.txt and the new `dash-X-update.txt` into the release on GitHub.
   Without the last one dash tells nobody.

## If a key is stolen

Remove its line from `trusted-keys.txt`, make a new spare one, and sign the next version with the
key that is left. Everybody who has updated is safe from then on.

## Limits

- 0.1.0-beta.1 does not look for updates. Its users start the new setup by hand, once.
- Windows still warns about the setup, because this signature is not a certificate for Windows.
  That one costs money and needs proof of identity.
- uBlock Origin Lite gets newer only with a new version of dash.
