# The list after beta.1

**Done in 0.1.0-beta.2:** the points of the first users, updates, the setup with one button, and a quicker start. See `CHANGELOG.md`. What stands below is still open and is
for beta.3 or later, together with: a second window, dash as the standard browser, opening files, watching while playing, moods and sharing.

## Small points

1. **A path of a file is still sent as a search** when other words stand before it (`see C:\x\j.pdf`), or when it has no drive.
2. "No" to a link to another program is only a cross. It wants a real "No" button.
3. A saved program shows "0 of 0 KB" for about 10 seconds.
4. While a program waits for your answer, it already lies in the folder under its real name.
5. Microsoft's download box in a private window lists downloads of the normal window.
6. Ctrl+J did nothing while that box had the keyboard. Seen once.
7. **For beta.3, known fault of beta.2:** right after a sleeping tab was woken, the first press on the cross or the three dots does nothing (6 of 6 in a test with a real mouse). The button lights up, and the second press works. A click in the page in between also helps. Without a tab that was just woken it always worked.
8. **For beta.3:** installing into another folder moves the entry in Windows' list of apps from the first dash to the new one, so the first can no longer be removed there. Wanted: say that a dash is there already, and offer to update it or to move it.
9. After removing dash, small files of the uninstaller stay in the folder for temporary files.
10. One middle click on a link opened no tab. Seen once, and perhaps the click missed.

## From before

- YouTube says "changes may not be saved" 1 time in 4.
- Clicks on other tabs while "Leave this page?" is open.
- Text in a normal page is lost on closing, unless the page itself asks.
- The search text stays in the address bar after Alt+Enter.
- A second private window lies exactly on the first.
- The address of a dragged link stays.
- Smoothness on the main monitor under a heavy build; tabs in Glass at 94.4 %; a dead engine process of 3 MB after a forced stop.

## The setup

- It is not signed, so Windows warns. That needs a certificate, which costs money.
- Not tried: a PC without WebView2, Windows 10, a drive that is really full, and the voice of a screen reader.

### Long paths

1. After removing dash and keeping the data, a long path is cut off on both sides ("dash is removed"). It should break into two lines.
2. In "Options" a long folder is cut off at the right, and nothing shows that it goes on.

## Memory of the engine

- In the 4-hour soak of 27 December the last quarter used 6.8 % more memory than the third; the limit is 5 %. WebView2 keeps about 10 KB for every tab
  that was opened and closed, in its browser and network processes. A window with WebView2 and without dash does the same. An idea to try: when only
  asleep or no tabs are left, end the engine and start it again.

## Handles

- For every "Save as" window about 8 handles stay until dash closes. **Most of it is Windows:** a program that does nothing but open that
  window kept 5 to 6 each time as well (801 after 10, 1,064 after 60). The rest, 2 to 3, is not explained; saving a page goes through more parts of Windows than the bare program.
- The handles after a restart by the switch for the graphics card are fixed: the new dash inherited them from the old one.

## Moving in

- With a running Chrome, Edge or Opera the open tabs are locked. dash does not get around that. Brave and Firefox are not on the test PC, so they are only tested with made-up profiles.

## Seen once

- `bench install` once said "dash has no window". It never came back; the test now says how dash ended.

## Libraries

- `paste` and `ttf-parser` are no longer looked after by their makers. No security problem is known, and there is no newer version. Only `ttf-parser` is in dash.
