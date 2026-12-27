# The list for beta.2

Nothing here is begun. 0.1.0-beta.1 has these points as they are.

## Small points

1. **A path of a file is still sent as a search** when other words stand before it (`see C:\x\j.pdf`), or when it has no drive.
2. "No" to a link to another program is only a cross. It wants a real "No" button.
3. A saved program shows "0 of 0 KB" for about 10 seconds.
4. While a program waits for your answer, it already lies in the folder under its real name.
5. Microsoft's download box in a private window lists downloads of the normal window.
6. Ctrl+J did nothing while that box had the keyboard. Seen once.
7. Very short clicks on minimize, maximize and close are sometimes lost. The tests cannot repeat it (30 of 30 work).
8. After removing dash, small files of the uninstaller stay in the folder for temporary files.
9. One middle click on a link opened no tab. Seen once, and perhaps the click missed.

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

- dash keeps about 8 handles of Windows for every "Save as" window, and about 8 more after every restart by the switch for the graphics card. Found by `bench leaks` on
  27 December. With "Save as", reserved memory also grew by about 3 MB in 30 rounds. Closing dash frees both. A likely reason for the second: the new dash inherits them from the old one.

## Libraries

- `paste` and `ttf-parser` are no longer looked after by their makers. No security problem is known, and there is no newer version. Only `ttf-parser` is in dash.
