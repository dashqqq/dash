# What dash changed here

This is `gpui_platform_windows` 0.3.0 from crates.io (Apache-2.0), with these changes.

The original asks every window to redraw at every screen refresh, 239 times a second on
a 239 Hz display, even when nothing has changed. GPUI already tells platforms when it
needs a frame (`frame_waker` and `schedule_frame`). This copy listens to that:

- `src/frame_demand.rs` (new): lets the vsync thread sleep until a frame is wanted. It
  still checks four times a second, so that a lost request could not freeze a window.
  It also knows how fast the screen of each window is, so that a window on a slow screen is
  not drawn at the speed of a fast one. A key or a mouse button is drawn without waiting.
- `src/platform.rs`: the vsync thread waits there, and skips refreshes that are not due.
- `src/platform.rs` (`start_next_prompt_in`): the folder in which the next question for a file
  or folder begins.
- `src/window.rs`: implements `frame_waker` and `schedule_frame`.
- `src/events.rs`, `src/direct_manipulation.rs`: messages and touchpad gestures count as
  a request too.

dash draws its own title bar. GPUI answers "is this a button of the window?" for the
place where it last saw the pointer, which is wrong for a finger or a pointer that jumps:

- `src/events.rs` (`point_at_title_bar`): tells GPUI the place first, and asks only in the
  top 48 pixels of the window.
- `src/events.rs` (`show_system_menu`): a right click on the title bar opens the menu of
  the window, which Windows only does for a title bar of its own.

A press on a menu must not make the menu the active window, or its owner stops being that and
closes it before the press arrives:

- `src/events.rs` (`WM_MOUSEACTIVATE`): a window with `WS_EX_NOACTIVATE` answers
  `MA_NOACTIVATE`. The original makes every window active.

A window opens where it was asked to, also with a bar at the top or left of the screen:

- `src/window.rs` (`retrieve_window_placement`), `src/display.rs` (`bar_offset`): Windows
  counts the place from the end of the bar, and the original did not take that into account.

GPUI draws an inactive window 30 times a second at most, whatever happens in it. dash turns that
off and does it itself:

- `src/frame_demand.rs` (`Attention`), `src/platform.rs`, `src/events.rs` (`note_attention`): the
  same limit, but not while the pointer is over the window or it is being scrolled, and until
  what that started has come to rest, two seconds at most. Menus have no limit, as before.

On a 239 Hz screen the original draws 120 pictures a second as soon as one of them takes a little too
long, and misses some whenever the PC is busy. Three causes:

- `src/events.rs` (`draw_window`): a refresh that arrived during the drawing was thrown away at its
  end, so the next picture was skipped as well. The window is marked as drawn before the drawing now.
- `src/frame_demand.rs` (`Pace`): follows the beat of the screen. Counting from the last picture,
  a refresh that Windows reported in time after a late one seemed too early.
- `src/vsync.rs` (`EARLY`): one wait that returns at once means that the refresh has come. Only
  several in a row mean a screen that is off.

Beside compilers on every core, dash drew 141 to 186 pictures a second where an empty WebView2 window
drew 223 to 236, because its threads waited behind them:

- `src/frame_demand.rs` (`draws_here`), `src/platform.rs`: the thread of the windows and the one that
  waits for the screen run one priority step above normal, as Chromium's do. No other thread does.

GPUI keeps the last place of the pointer when it leaves the window, so a tab or button stayed
lit when the pointer went quickly to the page:

- `src/events.rs` (`forget_pointer`), `src/window.rs` (`keyed`): the pointer is nowhere then.

- `src/events.rs` (`pretend_pointer`): only for tests, which send movements without a real pointer.
  Windows answers each of them with "it has left", and only that answer is left out.

Glass stays glass while another window is active:

- `src/events.rs` (`WM_NCACTIVATE`), `src/window.rs`: a window with a backdrop tells Windows that
  its frame is active. Windows draws plain gray otherwise.

What is under the pointer inside the window is always dash's own answer:

- `src/events.rs` (`handle_hit_test_msg`): inside the window dash always answers itself what is under
  the pointer, and Windows does not guess. **This cured nothing.** It was made for a finding
  that was withdrawn later: the snap layouts there came from another program's window.

To return to the original, delete this folder and the `[patch.crates-io]` section in
`Cargo.toml`.
