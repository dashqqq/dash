// Added by the dash project. The original wakes every window at every screen refresh,
// also when nothing has changed.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use gpui_util::ResultExt;
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::{
            DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, HMONITOR,
            MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
        },
        System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL},
    },
    core::PCWSTR,
};

/// Frames go on for this long after the last request, so that one that had to be
/// deferred does not wait for the check below.
const LINGER: Duration = Duration::from_millis(50);
/// Without any request, windows are still checked this often. A request that got lost
/// would delay a frame by no more.
const CHECK: Duration = Duration::from_millis(250);
/// A screen can be told to run at another speed. This is looked at so often.
const SCREENS: Duration = Duration::from_secs(2);

pub(crate) static FRAME_DEMAND: FrameDemand = FrameDemand::new();

/// For the threads that draw, and nothing else: one step before the work of other programs, as in
/// Chromium. A few hundred microseconds of drawing do not wait behind a compiler then.
pub(crate) fn draws_here() {
    // SAFETY: The handle stands for this thread and needs no closing.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) }.log_err();
}

/// Lets the vsync thread sleep while no window needs a frame.
pub(crate) struct FrameDemand {
    until: Mutex<Option<Instant>>,
    wake: Condvar,
    /// A key or a mouse button was pressed. What it changes is shown at once.
    pressed: AtomicBool,
}

impl FrameDemand {
    const fn new() -> Self {
        Self {
            until: Mutex::new(None),
            wake: Condvar::new(),
            pressed: AtomicBool::new(false),
        }
    }

    fn until(&self) -> MutexGuard<'_, Option<Instant>> {
        self.until.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Something may have to be drawn.
    pub(crate) fn request(&self) {
        self.request_for(LINGER);
    }

    /// The user has pressed something, so the next frame does not wait for its turn.
    pub(crate) fn hurry(&self) {
        self.pressed.store(true, Ordering::Relaxed);
        self.request();
    }

    /// Whether something was pressed since the last call.
    pub(crate) fn take_press(&self) -> bool {
        self.pressed.swap(false, Ordering::Relaxed)
    }

    pub(crate) fn request_for(&self, time: Duration) {
        let now = Instant::now();
        let mut until = self.until();
        let slept = until.is_none_or(|until| until <= now);
        *until = (*until).max(Some(now + time));
        drop(until);
        if slept {
            self.wake.notify_one();
        }
    }

    /// Returns at once while frames are wanted, and otherwise when one is, or it is
    /// time for a check.
    pub(crate) fn wait(&self) {
        let idle = |until: &mut Option<Instant>| until.is_none_or(|until| until <= Instant::now());
        drop(self.wake.wait_timeout_while(self.until(), CHECK, idle));
    }
}

/// A window that nobody uses draws no more often than this, which saves power.
const CALM: Duration = Duration::from_micros(33_333);
/// What the pointer or the wheel has started may go on for this long, even without a pause.
const OUTLIVES: Duration = Duration::from_secs(2);
/// A pause of this length means that nothing moves any more.
const PAUSE: Duration = Duration::from_millis(100);

/// Who uses which window.
pub(crate) static ATTENTION: Mutex<BTreeMap<isize, Attention>> = Mutex::new(BTreeMap::new());

pub(crate) fn attention() -> MutexGuard<'static, BTreeMap<isize, Attention>> {
    ATTENTION.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a window is in use: active, under the pointer, or being scrolled.
#[derive(Default)]
pub(crate) struct Attention {
    active: bool,
    pointed: bool,
    /// When the pointer or the wheel started something last that may still go on.
    started: Option<Instant>,
    /// It never becomes active, like a menu.
    always: bool,
}

impl Attention {
    pub(crate) fn never_active() -> Self {
        Self {
            always: true,
            ..Self::default()
        }
    }

    pub(crate) fn activated(&mut self, active: bool) {
        self.active = active;
    }

    pub(crate) fn pointed(&mut self, pointed: bool, now: Instant) {
        if self.pointed && !pointed {
            self.started = Some(now);
        }
        self.pointed = pointed;
    }

    pub(crate) fn scrolled(&mut self, now: Instant) {
        self.started = Some(now);
    }

    /// The time between two frames, if its screen shows one after `each`. `gap` is how long
    /// ago the last refresh was that anybody wanted.
    pub(crate) fn pace(&mut self, each: Duration, gap: Duration, now: Instant) -> Duration {
        if let Some(started) = self.started {
            let since = now.saturating_duration_since(started);
            // A pause from before it started says nothing about it.
            if since >= OUTLIVES || (gap > PAUSE && gap <= since) {
                self.started = None;
            }
        }
        match self.always || self.active || self.pointed || self.started.is_some() {
            true => each,
            false => each.max(CALM),
        }
    }
}

/// When a window heard of a refresh last, and when it draws next.
#[derive(Default)]
pub(crate) struct Pace {
    refresh: Option<Instant>,
    next: Option<Instant>,
    each: Duration,
}

impl Pace {
    /// How long ago the last refresh was.
    pub(crate) fn gap(&self, now: Instant) -> Duration {
        let last = self.refresh.unwrap_or(now);
        now.saturating_duration_since(last)
    }

    /// Whether the window may draw now. Refreshes come from the fastest screen, and one on a
    /// slower screen would draw frames that nobody sees. `each` is the time between two
    /// refreshes of its own screen.
    pub(crate) fn is_due(&mut self, each: Duration, pressed: bool, now: Instant) -> bool {
        let gap = self
            .refresh
            .replace(now)
            .map_or(each, |last| now.saturating_duration_since(last));
        let mut next = self.next.unwrap_or(now);
        if each < self.each {
            next = next.min(now + each);
        }
        self.each = each;
        // Half a refresh early is closer to the right time than half a refresh late.
        let is_due = now + gap.min(each) / 2 >= next;
        if is_due {
            // Windows reports a refresh late now and then, and the one after it in time. So this
            // follows the beat of the screen and does not count from the last frame.
            next += each;
            if next <= now {
                next = now + each;
            }
        }
        self.next = Some(next);
        is_due || pressed
    }
}

/// How fast each screen is.
#[derive(Default)]
pub(crate) struct Screens {
    known: HashMap<isize, Duration>,
    at: Option<Instant>,
}

impl Screens {
    /// The time between two refreshes of the screen with most of this window.
    pub(crate) fn refresh(&mut self, window: HWND, now: Instant) -> Duration {
        if self.at.is_none_or(|at| now.saturating_duration_since(at) > SCREENS) {
            self.known.clear();
            self.at = Some(now);
        }
        // SAFETY: Any handle is accepted, also of a window that is gone.
        let screen = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
        let each = self.known.entry(screen.0 as isize);
        *each.or_insert_with(|| Duration::from_secs(1) / speed(screen).unwrap_or(60))
    }
}

/// In refreshes a second.
fn speed(screen: HMONITOR) -> Option<u32> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: Both structures say how large they are and outlive the calls.
    let found = unsafe {
        GetMonitorInfoW(screen, (&raw mut info).cast()).as_bool()
            && EnumDisplaySettingsW(
                PCWSTR(info.szDevice.as_ptr()),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
            .as_bool()
    };
    // 0 and 1 stand for whatever the hardware does.
    (found && mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_that_draw_come_before_other_work() {
        let priority = || {
            // SAFETY: As above.
            unsafe { windows::Win32::System::Threading::GetThreadPriority(GetCurrentThread()) }
        };
        let raised = std::thread::spawn(move || {
            draws_here();
            priority()
        });
        assert_eq!(raised.join().unwrap(), THREAD_PRIORITY_ABOVE_NORMAL.0);
        assert_eq!(priority(), 0);
    }

    fn waited(demand: &FrameDemand) -> Duration {
        let start = Instant::now();
        demand.wait();
        start.elapsed()
    }

    #[test]
    fn it_sleeps_only_while_nothing_is_wanted() {
        let demand = FrameDemand::new();
        assert!(waited(&demand) >= CHECK - Duration::from_millis(5));
        demand.request();
        assert!(waited(&demand) < LINGER);
        std::thread::sleep(LINGER);
        assert!(waited(&demand) >= CHECK - Duration::from_millis(5));
    }

    /// Frames in one second of a window on a screen of this speed, while refreshes come from
    /// one of that speed.
    fn frames(own: u32, fastest: u32) -> usize {
        let (mut pace, start) = (Pace::default(), Instant::now());
        let [each, refresh] = [own, fastest].map(|hertz| Duration::from_secs(1) / hertz);
        (0..fastest)
            .filter(|&number| pace.is_due(each, false, start + refresh * number))
            .count()
    }

    #[test]
    fn a_window_draws_at_the_speed_of_its_own_screen() {
        for hertz in [60, 75, 120, 144, 165, 239, 240, 360] {
            assert_eq!(frames(hertz, hertz), hertz as usize, "{hertz} Hz");
        }
        for (own, fastest) in [(60, 239), (60, 144), (75, 240), (144, 240)] {
            let count = frames(own, fastest);
            let most = own as usize * 5 / 4;
            assert!((own as usize * 4 / 5..=most).contains(&count), "{own} {fastest}: {count}");
        }
    }

    /// A busy PC reports some refreshes late and the ones after them in time.
    #[test]
    fn a_late_refresh_does_not_cost_the_next_one() {
        let each = Duration::from_secs(1) / 240;
        for (own, wanted) in [(240, 240..=240), (60, 58..=62)] {
            let (mut pace, start) = (Pace::default(), Instant::now());
            let own = Duration::from_secs(1) / own;
            let count = (0..240)
                .filter(|&number| {
                    let late = each.mul_f64([0., 0., 0.55, 0., 0.3][number as usize % 5]);
                    pace.is_due(own, false, start + each * number + late)
                })
                .count();
            assert!(wanted.contains(&count), "{count} instead of {wanted:?}");
        }
    }

    /// Frames in a second of a window that is not active, on a fast screen.
    fn drawn(attention: &mut Attention, pace: &mut Pace, from: Instant) -> usize {
        let each = Duration::from_secs(1) / 240;
        let due = |&number: &u32| {
            let now = from + each * number;
            let own = attention.pace(each, pace.gap(now), now);
            pace.is_due(own, false, now)
        };
        (0..240).filter(due).count()
    }

    #[test]
    fn a_window_that_nobody_uses_is_calm() {
        let (start, second) = (Instant::now(), Duration::from_secs(1));
        let (mut it, mut pace) = (Attention::default(), Pace::default());
        let calm = 28..=33;
        assert!(calm.contains(&drawn(&mut it, &mut pace, start)));
        it.activated(true);
        assert_eq!(drawn(&mut it, &mut pace, start + second), 240);
        it.activated(false);
        assert!(calm.contains(&drawn(&mut it, &mut pace, start + second * 2)));
        it.pointed(true, start + second * 3);
        assert_eq!(drawn(&mut it, &mut pace, start + second * 3), 240);
        // What it started goes on, but not for ever.
        it.pointed(false, start + second * 4);
        assert_eq!(drawn(&mut it, &mut pace, start + second * 4), 240);
        assert_eq!(drawn(&mut it, &mut pace, start + second * 5), 240);
        assert!(calm.contains(&drawn(&mut it, &mut pace, start + second * 6)));
        // What starts after a long rest is not taken for a rest.
        it.pointed(true, start + second * 20);
        it.pointed(false, start + second * 20);
        assert_eq!(drawn(&mut it, &mut pace, start + second * 20), 240);
        it.scrolled(start + second * 21);
        // After a pause, whatever moves next has nothing to do with it.
        assert_eq!(drawn(&mut it, &mut pace, start + second * 21), 240);
        let later = start + second * 22 + PAUSE * 2;
        assert!(calm.contains(&drawn(&mut it, &mut pace, later)));
        let mut menu = Attention::never_active();
        assert_eq!(drawn(&mut menu, &mut pace, start + second * 30), 240);
    }

    #[test]
    fn a_press_does_not_wait() {
        let demand = FrameDemand::new();
        let (mut pace, now) = (Pace::default(), Instant::now());
        let (each, refresh) = (Duration::from_millis(16), Duration::from_millis(4));
        assert!(pace.is_due(each, demand.take_press(), now));
        assert!(!pace.is_due(each, demand.take_press(), now + refresh));
        demand.hurry();
        assert!(pace.is_due(each, demand.take_press(), now + refresh * 2));
        assert!(!pace.is_due(each, demand.take_press(), now + refresh * 3));
    }

    #[test]
    fn a_request_wakes_it() {
        let demand = FrameDemand::new();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(50));
                demand.request();
            });
            assert!(waited(&demand) < CHECK - Duration::from_millis(50));
        });
    }
}
