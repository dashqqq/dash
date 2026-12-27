# Security

dash is an early test version by one person. Only the newest version is looked after.

## Report a problem privately

Please don't write security problems in a public issue. Use GitHub's private reports:

1. Open the [Security page](https://github.com/dashqqq/dash/security) of dash and choose "Report a vulnerability".
   You need a GitHub account. [This link](https://github.com/dashqqq/dash/security/advisories/new) goes there directly.
2. Write what someone could do with it, and the steps to see it happen.
3. Add the version of dash (menu, Settings) and of Windows (Windows key and R, `winver`).

Only the people who look after dash can read your report, and you can talk about it there. There is no reward and no promised time for an answer.

If you don't see that button, open an [issue](https://github.com/dashqqq/dash/issues) that says only "I have a security problem to report",
without any details.

## What belongs here

- A web page that gets out of its tab, reads other tabs or files, or shows a false address or lock in dash
- dash starting a program or saving a file without asking, where it should ask
- Private windows, saved passwords or "Agent mode" giving away more than [PRIVACY.md](PRIVACY.md), [docs/VAULT.md](docs/VAULT.md) and
  [docs/AGENT.md](docs/AGENT.md) say
- The setup

Faults of WebView2 itself, which shows the pages, belong to [Microsoft](https://msrc.microsoft.com/report/vulnerability/new). If you aren't sure, report it here.
