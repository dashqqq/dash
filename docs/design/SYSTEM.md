# dash design system

Extends [LOOK.md](../LOOK.md), which still defines the glow, the sprites' first form and the
page inset. Where the two differ, this file wins. The values live in `crates/ui/src/theme.rs`
and `motion.rs`; no view may hold a colour, size or duration of its own.

## The idea

dash is the browser with a companion that looks after your PC. Pages are the content, dash is
the quiet room around them, and the companion is the only thing in that room with a character.

1. **One idea per screen.** Each screen has one title and one main thing to do. Everything else
   is quieter, or on another screen.
2. **Order by space, not by lines.** Groups are held together by distance. A line is allowed
   only where things scroll past each other or high contrast is on.
3. **One accent at a time.** The accent means "selected", "focused" or "go on". Never decoration.
4. **Words a friend would use.** Say what happened and what helps. No codes, no blame, no "please".
5. **Nothing moves without a cause**, and nothing keeps moving.

## Colour roles

Each theme fills the same roles. A view asks for a role, never for a colour.

| Role | Used for |
|---|---|
| `chrome` | The room: sidebar, tab strip, toolbar |
| `page` | dash's own pages, where a web page would be |
| `raised` | Fields, menus, panels and dialogs |
| `hover`, `selected` | A row or button under the pointer; the chosen one |
| `border` | The edge of a field or panel; 1 px |
| `text`, `muted` | What to read; what to read second |
| `accent`, `on_accent` | Focus, choice, the main button; text on it |
| `highlight` | Behind selected text |
| `warning`, `danger` | Something to check; something that cannot be undone |

Rules, checked by a unit test for every theme, light, dark and private, and any accent:
text and muted text have 4.5:1 on every surface they can stand on; text on the accent has
4.5:1; the accent has 3:1 against surfaces. A chosen accent that fails is moved lighter or
darker until it passes, and Settings shows the result.

## Themes

| Theme | Idea | Scene on a new tab | Its own detail | Light | Dark |
|---|---|---|---|---|---|
| Dash | Ink and paper, sea green | Four sheets of cut paper as hills | – | yes | yes |
| Glass | Windows' own Mica or blur behind the chrome. Pages and menus stay solid | The desktop itself; the words stand on a panel | Tabs like pills | yes | yes |
| Ink | True black, hairline edges, for OLED | A few stars | Almost straight corners, one bright line at the selected tab | – | yes |
| Dusk | Warm paper; ember in the dark | A low sun, trees with long shadows | Softer corners | yes | yes |
| Monsoon | Wet leaves, rain blue accent | Wet hills one behind the other, mist, rain | Tabs like leaves | yes | yes |
| Arcade | Square corners, hard two-pixel edges, stepped motion | A skyline of large pixels, some windows lit | Square | yes | yes |

Nothing that stands out in a scene is behind the search box, the sites or their names: not
the sun, a tree, a tower, a star or a drop of rain, and no edge of a hill where there is room
for it lower down. A test checks this for 2,400 sizes of the window.

A scene (`scene.rs`) is still, is drawn only when the window is, and costs nothing in between.
All its colours come from the theme, and a unit test holds every one of them to 4.5:1 behind
text. The switch "Plain background" turns scenes off. High contrast and private windows have none.

Glass lays a tint over the blur that is strong enough for 4.5:1 over pure white and over pure
black. It becomes solid when Windows' transparency is off, on battery saver, in high contrast
and in private windows. High contrast always wins over every theme and accent. Private windows
keep their own violet, so that they can never be mistaken.

"Follow Windows" is separate from the theme and picks light or dark, and may also take the
accent that is set in Windows.

## Type

Segoe UI Variable where Windows has it, else Segoe UI. Figures that change use the same width.

| Name | Size / line | Weight | Used for |
|---|---|---|---|
| hero | 40 / 48 | semibold | New tab page |
| title | 24 / 32 | semibold | The title of a screen |
| heading | 15 / 22 | semibold | A group in a screen |
| body | 13 / 20 | regular | Everything |
| small | 12 / 16 | regular | Second lines, figures, shortcuts |

Two weights, no italics, no capitals for emphasis. A line of text is at most 68 characters.

## Space and size

Steps: 4, 8, 12, 16, 24, 32, 48. Inside a control 8, between controls 8, between groups 24,
around a screen 32 or 48. A row is 32 high, a button or field 32, a small button in a row 24.
Text in neighbouring rows starts on the same line down the screen; so do icons.
Screens such as Settings have one column of at most 640.

## Corners and depth

| Level | Corner | Depth |
|---|---|---|
| Small button in a row, icon plate | 5 | none |
| Button, field, tab, row | 8 | none |
| Panel, card, menu, page area | 10 | menus and panels: Windows' own shadow |

Inner corners are outer corners minus the padding. There are three levels only: the room, the
page, and what floats above. Nothing else has a shadow.

## Icons

Own drawings on a 16 by 16 grid, one 1.4 px line, round ends, open shapes. Filled only when
something is switched on. In `text`. An icon without a word next to it has a spoken name.

## Controls

- **Main button**: filled with the accent. At most one on a screen.
- **Button**: `hover` as its surface, no edge. **Quiet button**: only its text until pointed at.
- **Switch**: 36 by 20 with a sliding knob. Never the words On and Off alone.
- **Choice**: segments in one capsule; the marker slides to the chosen one.
- **Field**: `raised` with a border; the border becomes the accent when focused.
- **Focus**: a 2 px accent ring, only when the keyboard is used.
- **Row in a menu or list**: the marker slides from row to row instead of jumping.

## Motion

| What | Time | Curve |
|---|---|---|
| Hover, press | shows at once, fades out in 80 ms | spring |
| Another section of a page | 90 ms | spring |
| Wheel | 140 ms to the new place; a touchpad is followed as it moves | spring |
| Menus and panels open | 130 ms, fading in over 6 px | spring |
| Menus and panels close | 100 ms, fading out | spring |
| Tab opens, closes, moves | 180 ms | critically damped spring |
| Switches, markers | 110 ms | spring |
| Own page appears | 90 ms, fading in over 6 px | spring |

- While something moves, each window draws as often as its own screen shows a picture. No frame when
  nothing moves.
- Input always acts at once; motion only shows it afterwards. A click on a moving thing counts.
- Everything can be interrupted and goes on from where it is, with its speed. Never from the start.
- Only position, size, colour and opacity move. Text never scales or blurs.
- Windows' "animation effects" off: everything jumps to its end, and the companion holds still
  poses. Arcade steps through 4 positions instead of gliding.
- A page is never moved or faded, because it is a window of its own.

New tabs fade in and grow to their full height, and the tabs below them make room.

## The title bar

dash draws it itself. The buttons of the window stand in the toolbar row in the sidebar layout,
and in the row of tabs in the other. Each is 46 wide and as high as its row, and close turns
red. Windows is told where they are, so snap layouts, double click and the menu of the window
work as everywhere. Between the last tab and the buttons at least 32 stay free, to drag the
window by.

## Sound

None. dash never plays a sound of its own.

## The companion

| | Its way | Usual name |
|---|---|---|
| Cat | Elegant. Pretends not to care | Bo |
| Red panda | Cuddly, clumsy, easily amazed | Wa |
| Baby rhino | Small, heavy and very brave | Bhola |
| Owl | Wise at night, sleepy by day | Tuli |

- It stands on the ledge at the foot of the sidebar, or on the free part of the strip. It never
  covers a page, a tab's text or a button, and never takes the keyboard.
- On a new tab it leaves the ledge and sits on the search box, 2 to 2.5 times as large. It looks
  at what is typed and at the site under the pointer, and makes way when suggestions open. In a
  low window it stays on the ledge. There is only ever one of it.
- Beside a sleeping tab, and at a heavy one, the row makes room for it.
- It speaks in one short line of `small` text beside it, only when it has something to say.
- It is still most of the time. Life comes in short bursts with long, uneven pauses.
- What comes first: being held, then a reaction to the user, a file to bring, a heavy tab, no
  internet, sound, a tab that fell asleep, and last its own habits.
- Every reaction has four variations and never shows the same one twice in a row.
- It offers to put a tab to sleep only from 500 MB, at most every 30 minutes, and waits twice as
  long after each "no", up to a week. It never asks again about a site where the answer was no.
- Nothing about it runs while dash is in the background, minimised or in full screen.
- Pixel art: whole screen pixels only, so it is sharp at every scaling.

## Checklist for a screen

1. Can you say in one sentence what it is for? Is that its title?
2. Is there at most one main button?
3. Cover the title: is it still clear what to look at first?
4. Do left edges, baselines and icons line up, at 100, 125 and 150 %?
5. Could a word, line or button go without anyone missing it? Then remove it.
6. Does it work with the keyboard only, and does a screen reader say something sensible?
7. Does it look right empty, with one thing, and with too many?
