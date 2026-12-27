# dash: look, video glow and cat

The layout, the glow around videos, and the pixels of the first cat.

## 1. Look

Since version 1, [design/SYSTEM.md](design/SYSTEM.md) defines colours, themes, type, corners and
motion. The layout below, and the glow still hold; the cat has become four companions.

Keep the existing colour tokens, type sizes, 7 px radius and 4/8/12 spacing. Changes:

| Part | Target |
|---|---|
| Sidebar | No border between sidebar, toolbar and page; one continuous chrome colour |
| Page area | Inset 10 px at the right and bottom and 4 px at the left in the sidebar layout. Rounded corners only if the page window allows it cheaply; square is fine |
| Tabs | 36 px awake, 32 px asleep, 2 px apart, radius 7 px |
| Sleeping tabs | The site's own icon at 45%, with a small moon on its corner; muted text; estimated MB at the right. The first letter of the site only if it has no icon |
| Tabs along the top | 200 px wide, then narrower: the selected one down to 120 px, the others to 40 px, where only the icon is left. Only then does the row scroll, with the wheel, and its cut ends fade. The selected tab is always fully in view |
| Names of tabs | A name that is too long fades out. After 0.45 s under the pointer the whole name, the site and what sleep saves appear in a small box |
| Address bar | In light themes a line around it with at least 2:1 contrast to everything beside it |
| Sidebar foot | 60 px ledge for the cat, a 2 px line under it, then a 38 px status line |
| Horizontal layout | Active tab joins the toolbar in the raised colour; the cat uses free space right of the new-tab button |
| New tab page | "Where to?" at 40 px semibold, 52 px search box, 4 x 2 grid of sites. Local, no network requests |

If the horizontal layout has under 100 px free, hide the cat instead of squeezing tabs.

## 2. Video glow

The chrome around the page softly takes on the colours of the playing video.

- Runs only when the active tab has a playing, visible video and dash is focused. Otherwise it does no work.
- Sample at most twice a second: draw the video to a tiny canvas (about 16 x 9) and return 3 average colours (left, top, right).
- Do not use a plain script call from the host: a test found that it counts as a user click. Use the developer-tools route or another route proven not to.
- Page-supplied colours are untrusted: accept only three valid RGB values.
- If sampling fails (protected or cross-origin video), show no glow. Never retry in a loop.
- Blend into the chrome colour: up to 80% strength in dark theme, much lighter in light theme. All text must keep at least 4.5:1 contrast.
- Change colour in a few steps over about 0.6 s on a timer, never at screen refresh rate.
- If GPUI has no radial gradient, use two-stop linear gradients or a small pre-rendered image.
- Setting: Video glow on/off, default on. No colour changes over time when Windows animations are off.

## 3. Cat (replaced)

Since version 1 there are four companions, and [design/SYSTEM.md](design/SYSTEM.md#the-companion)
describes them. The sprites below are those of the first cat. dash no longer draws them.

## 4. Sprites

One character is one pixel; `.` is transparent. Convert to one small texture at build time.

| Key | Part | Colour |
|---|---|---|
| `b` | fur | `#7d8a9f` |
| `s` | stripes, closed eyes | `#566175` |
| `w` | white fur | `#f6f2ea` |
| `e` | eyes | `#14181d` |
| `n` | nose | `#e8939b` |
| `c` | collar, headphones, file edge | `#23a37d` |
| `p` | paper | `#ffffff` |

### walk_1 (22 x 14)

```text
..............b....b..
.bb...........bb..bb..
bb............bbbbbb..
b.............bebbeb..
b............bbbbbbbb.
bb...........bwwnnwwb.
.bbbbbbbbbbbbbwwwwww..
..bbsbbsbbsbbbcccccc..
..bbsbbsbbsbbbww......
..bbbbbbbbbbbbww......
..bbbbwwwwwwbbb.......
..bb.bb....bb.bb......
..bb.bb....bb.bb......
..ww.ww....ww.ww......
```

### walk_2 (22 x 14)

```text
..............b....b..
.bb...........bb..bb..
bb............bbbbbb..
b.............bebbeb..
b............bbbbbbbb.
bb...........bwwnnwwb.
.bbbbbbbbbbbbbwwwwww..
..bbsbbsbbsbbbcccccc..
..bbsbbsbbsbbbww......
..bbbbbbbbbbbbww......
..bbbbwwwwwwbbb.......
..bbbb.....bbbb.......
...bb.......bb........
...ww.......ww........
```

### sit (14 x 13)

```text
..b......b....
..bb....bb....
..bbbbbbbb....
..bbebbebb....
..bwwnnwwb....
...wwwwww.....
...cccccc.....
..bbwwwwbb....
..bbwwwwbb..b.
.bbbwwwwbbb.bb
.bbbwwwwbbb..b
.bbbbwwbbbb.bb
.bbwwbbwwbbbb.
```

### sit_blink (14 x 13)

```text
..b......b....
..bb....bb....
..bbbbbbbb....
..bbsbbsbb....
..bwwnnwwb....
...wwwwww.....
...cccccc.....
..bbwwwwbb....
..bbwwwwbb..b.
.bbbwwwwbbb.bb
.bbbwwwwbbb..b
.bbbbwwbbbb.bb
.bbwwbbwwbbbb.
```

### listen (14 x 13)

```text
..bccccccb....
.cbbbbbbbbc...
.cbbbbbbbbc...
ccbbebbebbcc..
ccbwwnnwwbcc..
...wwwwww.....
...cccccc.....
..bbwwwwbb....
..bbwwwwbb..b.
.bbbwwwwbbb.bb
.bbbwwwwbbb..b
.bbbbwwbbbb.bb
.bbwwbbwwbbbb.
```

### nap (18 x 9)

```text
...........b...b..
....bbbbbb.bb.bb..
..bbbsbbsbbbbbbbb.
.bbbbsbbsbbbssbss.
.bbbbbbbbbbbwwnww.
bbbbbbbbbbbbwwwww.
bbbbbbbbbbbbbbbbb.
bssssssssssssbbbb.
.bbbbbbbbbbbbwwb..
```

### carry_1 (28 x 14)

```text
..............b....b........
.bb...........bb..bb........
bb............bbbbbb........
b.............bebbeb........
b............bbbbbbbbccccccc
bb...........bwwnnwwbcpppppc
.bbbbbbbbbbbbbwwwwww.cpcccpc
..bbsbbsbbsbbbcccccc.cpppppc
..bbsbbsbbsbbbww.....cpcccpc
..bbbbbbbbbbbbww.....cpppppc
..bbbbwwwwwwbbb......ccccccc
..bb.bb....bb.bb............
..bb.bb....bb.bb............
..ww.ww....ww.ww............
```

### carry_2 (28 x 14)

```text
..............b....b........
.bb...........bb..bb........
bb............bbbbbb........
b.............bebbeb........
b............bbbbbbbbccccccc
bb...........bwwnnwwbcpppppc
.bbbbbbbbbbbbbwwwwww.cpcccpc
..bbsbbsbbsbbbcccccc.cpppppc
..bbsbbsbbsbbbww.....cpcccpc
..bbbbbbbbbbbbww.....cpppppc
..bbbbwwwwwwbbb......ccccccc
..bbbb.....bbbb.............
...bb.......bb..............
...ww.......ww..............
```

## 5. Accept when

| Check | Limit |
|---|---|
| Settled idle CPU, cat sitting | Under 1%, and no more than 0.1 points above the same build with the cat off |
| Extra CPU, cat walking | 0.2 points or less |
| Extra CPU, glow on during a video | 0.5 points or less across dash and WebView2 |
| Extra interface memory | 5 MB or less |
| First page at startup | Still under 1 s |

Also check both layouts in both themes, 100%, 125% and 150% scaling, fullscreen, and Windows animations off.
