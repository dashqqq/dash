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

**The test failed.** With beta.1, on 27 December 2026, the last hour is 6.8 % above the third, and the limit is 5 %. From the first hour to the last it is 21 %. For each tab, WebView2's
browser process kept about 7 KB and its network process about 3 KB. A plain window with WebView2 and without dash showed the same.

The same test with the next versions, and the run of beta.1 again with its reserved memory:

| MB | beta.1, 27 Dec | beta.2, 29 Dec | beta.3, 30 Dec | beta.3, 31 Dec | beta.4, 31 Dec | beta.4, 1 Jan |
|---|---|---|---|---|---|---|
| In RAM, hour 1 | 103.7 | 107.0 | 89.8 | 104.1 | 71.5 | 107.4 |
| Hour 2 | 110.2 | 113.8 | 92.3 | 113.2 | 77.9 | 116.1 |
| Hour 3 | 117.4 | 118.2 | 95.8 | 120.0 | 87.0 | 73.1 |
| Hour 4 | 125.5 | 126.6 | 100.4 | 125.9 | 95.5 | 88.0 |
| Third to fourth hour, in RAM | 6.9 % | 7.1 % | 4.8 % | 4.9 % | 9.8 % | 20 % |
| The test says | failed | failed | failed | passed | failed | failed |
| Reserved, hour 1 | 252.8 | 256.8 | 248.2 | 250.0 | 260.5 | 259.1 |
| Hour 2 | 264.0 | 266.6 | 253.5 | 263.3 | 273.6 | 272.8 |
| Hour 3 | 274.4 | 276.1 | 259.5 | 271.6 | 278.4 | 281.1 |
| Hour 4 | 284.7 | 289.4 | 263.4 | 282.3 | 292.9 | 292.1 |
| Growth an hour, second half, in RAM | 7.9 | 8.0 | 4.3 | 5.8 | 8.1 | 13.0 |
| The same, reserved | 10.6 | 12.6 | 4.2 | 10.6 | 12.3 | 10.5 |

**How high the figures in RAM stand cannot be compared between these runs.** Windows had moved memory out of RAM: 14.3 MB in minute 10 of beta.3's first run, 25.5 and 18.3 MB in minutes 9 and 14 of beta.4's first run, and 53.9 MB in minute 116 of its second.
Reserved memory, which counts it too, hardly changed in those minutes. An earlier version of this page showed only the figures in RAM.

**Two runs of the same version differ a lot:** with beta.3 reserved memory grew by 4.2 MB an hour in one run and by 10.6 in the other. So small differences between versions mean little.

**beta.4 is published as an exception.** The rule, set before the runs of 31 December and 1 January: in the second half beta.4 may grow at most 2 MB an hour more in RAM than beta.3. It grew 7.2 MB an hour more (13.0 and 5.8). In reserved memory both grew alike (10.5 and 10.6).

dash itself, without WebView2, reserves about 8 MB more with beta.4 than with beta.3, from the first minute on.

The test cuts off the decimals before it compares. In the first run of beta.3 it sees 95 and 100 MB and says "failed", at 4.8 %. In the second it sees 120 and 125 MB and says "passed", at 4.9 %. We left it so.

## An hour of video

beta.3, 30 December 2026, measured with a test that comes with the next version: a video in front of ten tabs. Memory in the four quarters: 167, 151, 158 and 153 MB. 1.75 to 1.87 % of the processor. 25 pictures a second, 24.7 in the slowest minute.

## Not measured

A start after switching on the PC, memory with ad blocking on, and any other PC.
