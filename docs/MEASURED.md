# Measurements

Where the numbers in the README come from. All on 27 December 2026, on one PC, with the published `dash.exe` of 0.1.0-beta.1 and `bench` from
this repository. Your PC will give other numbers.

**The PC:** Ryzen 5 5600X, 16 GB of memory, RTX 4060, Windows 11 build 26300, WebView2 159, screen 1920 × 1080 at 240 Hz.

**Counting:** all processes, those of WebView2 too. Memory is what is in RAM and belongs to dash alone (private working set); "reserved" is private committed memory.
Processor is the share of the whole PC (12 threads). Ad blocking was off. Middle value, with the lowest and highest in brackets.

## Memory, 10 websites

`bench sites`, 3 runs, new profile each time. The test pauses and closes the tabs early, so that nobody has to wait 15 minutes.

| | In RAM | Reserved |
|---|---|---|
| All loaded | 1057 MB (1028–1062) | 1476 MB (1448–1489) |
| 9 paused | 996 MB (964–998) | 1409 MB (1379–1428) |
| 9 closed, after 10 seconds | 544 MB (530–574) | 883 MB (858–929) |
| 9 closed, after 40 seconds | 319 MB (307–321) | 551 MB (527–551) |

A second measurement with the usual times of dash, and other tools, gave 1021 MB (956–1037) with all loaded. The README has the higher number.

## Processor at rest

| | |
|---|---|
| 10 tabs, minute 1 to 5 after loading | 0.35 % (0.24–0.37), second measurement, 3 rounds |
| 9 tabs paused | 0.23 % (0.10–0.25), `bench idle`, 3 runs |
| 9 tabs closed by dash | 0.09 % (0.08–0.10), `bench idle`, 3 runs |

## Start, new profile

Two measurements. The files were already in Windows' cache, so this is not the first start after switching on the PC.

| | Window is there | A small page is there |
|---|---|---|
| `bench startup`, 5 runs | 269 ms (267–337) | 605 ms (589–665) |
| Second measurement, 3 rounds, the page says itself when it is drawn | 287 ms (282–287) | 784 ms (780–876) |

The README has the slower one.

## Suggestions in the address bar

`bench suggest`, 50,000 pages in the history, 70 searches: from typing to the screen 8.7 ms, slowest 12.0 ms.

## Video

One 1080p film with 30 pictures a second for 30 seconds: 4.55 % of the processor (4.10–4.56), 3 rounds.
Chrome and Edge, measured the same way, needed less. They also showed the first page sooner.

## Four hours of tabs

`bench soak --minutes 240`: tabs were opened, paused, closed and opened again, 5,994 in all. dash did not crash.

| Hour | Memory in RAM, middle value | Handles |
|---|---|---|
| 1 | 103 MB | 3702 |
| 2 | 110 MB | 3714 |
| 3 | 117 MB | 3715 |
| 4 | 125 MB | 3717 |

**The test failed.** The last hour is 6.8 % above the third, and the limit is 5 %. From the first hour to the last it is 21 %. For each tab, WebView2's
browser process kept about 7 KB and its network process about 3 KB. A plain window with WebView2 and without dash showed the same.

## Not measured

A start after switching on the PC, memory with ad blocking on, an hour of video, and any other PC.
