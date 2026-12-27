# Passwords from another browser

WebView2 can save passwords that you type, but no program can hand it a list of them: its
API has a switch for saving and one for deleting, and nothing for adding. So dash has a small
vault of its own for passwords that you bring in the export file of another browser. It is
**off at first**, and dash works without it.

## What it does

- Turning it on needs Windows Hello. Without it, the switch stays off and says why.
- You export the passwords in the other browser yourself and choose the file. dash never
  takes them out of another browser, never decrypts its files and never copies cookies.
- Windows encrypts the list for your account (DPAPI). The file is `logins` in the profile.
- The key in the address bar is there on every encrypted page. It does not say whether dash
  has a password for the site, because dash does not know that before Windows Hello.
- After your click, Windows Hello asks. dash then fills in the login for **exactly** this
  site: same name, same port, https, with a valid certificate. `www.bank.example` and
  `bank.example` are different sites. With several names you choose one.
- **One yes, one password.** Every filling asks Windows Hello again, also a second later on the
  same page. dash keeps only the logins of this page, and only until one is filled in. It
  forgets them at once if you close the list, change the tab, lock the PC or close dash, and
  after 60 seconds if you do not choose.
- Before filling, dash looks where the form says that it sends. Without encryption: refused.
  To another site: dash names that site and asks you.
- Private windows have no key unless you allow it in Settings.
- After bringing them, dash says that the export file is readable text and offers to delete it. That skips the recycle bin,
  but does not wipe the disk.
- It does not save new passwords, and it does not sync, export or generate them.

## What it protects from

| Danger | What dash does |
|---|---|
| A look-alike site, or a page inside a frame | Compares the whole site, twice: in dash before Windows Hello and after it, and in the page itself in the moment of filling. Frames get nothing |
| A page that changes, or another tab, while Windows Hello asks | The yes was for one site in one tab. Anything else gets nothing |
| A page that asks for a password by itself | Filling starts only with a click in dash's own interface. A page cannot see or press the key |
| A bad certificate, or a page without encryption | No key, also after you go on past the warning. The engine refuses as well |
| A form that sends to another place | Without encryption: not filled. To another site: dash asks. **A page can also send with a script, and dash cannot see that before it happens** |
| Someone who comes while the list of names is open | It closes when the PC is locked, and after 60 seconds |
| Someone who finds the disk or a copy of the profile | The file is of no use without your Windows account |
| Someone at your unlocked PC | Windows Hello asks before filling. **See below: this stops a person, not a program** |
| Logs, history, crash of dash | Passwords and names are never logged. Error messages of the import do not quote the file |

## What it does not protect from

- **Programs that run as you.** Any program under your Windows account can ask Windows to
  decrypt the file, without Windows Hello. Windows Hello is a question that dash asks, not a
  part of the encryption. This is also how far browsers go for most programs, but some, such
  as Chrome, now make it harder. A password manager with a main password protects better.
- **Someone who knows your Windows password or PIN.**
- **The site itself.** Once filled in, the page has the password, with every script in it.
- **Traces in memory.** dash overwrites its own copies. The engine makes more, which dash cannot
  clear directly, so dash sends it harmless messages of the same size that take their places. Two seconds
  after filling, the tests find no copy in dash or in the engine, except in the page itself.
  That depends on habits of the engine that Microsoft may change, and memory that Windows wrote
  to the disk was not searched.
- **Other copies of the export file**, in OneDrive, a backup or the recycle bin. Deleting it
  does not wipe the disk either.

## Tested

`bench vault` first checks that
the release build offers and fills in nothing on any page without encryption (10 checks). Then,
in a separate build that takes pages of this PC, with made-up logins, 86 checks: every row of the first table except the
certificate, which was tried by hand in the release build, and the finder of the disk; that no file of the profile holds a password, a name or
a site that was not visited; that it is off at first; that deleting deletes. The unit tests of
`crates/vault` check 16 kinds of look-alike addresses, and that a changed file is refused.

Tests use another file, which they may open without Windows Hello. The real one refuses that:
the kind is part of the encryption, and there is a unit test for it.

**Not tested: the real question of Windows Hello.** It needs a person.
