# Fuzzing

Feeds changed input, again and again, to everything in dash that reads what others wrote, and
keeps whatever reaches new code. It is not part of the workspace or of any build of dash: the
functions that it calls exist only with `--cfg fuzzing`.

    powershell -File scripts/fuzz.ps1 -Minutes 20

A find is a panic (also for a number that overflows), more than 5 seconds for one input, or more
than 1.5 GB of memory. It is written to `target/fuzz/found`. Try one again with
`target/fuzz-build/…/fuzz.exe NAME FILE`. Each one that was fixed becomes a test beside the reader.

| Name | What | From |
|---|---|---|
| lists | HLS and DASH lists | sites |
| films | MP4 and MPEG-TS, all frames | sites |
| answers | `Content-Range`, dates, redirects, addresses, the notes of downloads | servers, the disk |
| gate | requests that go through the agent's gate | pages |
| page | page as clean text, file names | pages |
| names | answers of name servers | the network |
| bookmarks | bookmark files | files |
| words | typed text, addresses, names of sites, checksums | the user, pages |
| tabs | session files of Chromium, packed files of Firefox | other browsers |
| chromium, firefox | whole profiles | other browsers |
| passwords | exported passwords, the opened vault | files |
| agent | what an agent's program says | another program |
| database | `dash.db` with damage | the disk |

It is written here, with the compiler's own branch counters, because the usual tool (cargo-fuzz)
needs a nightly compiler.
