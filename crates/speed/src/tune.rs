//! How many connections really help? It tries, measures and steps back. It knows no network
//! and no clock, only what it is told.

use std::time::Duration;

/// Never more, whatever they would bring.
pub const MOST: usize = 16;

/// A higher number must make the whole faster by this much, or it goes again.
const CLEARLY: f64 = 1.15;
/// Speeds are measured over this time.
const WINDOW: Duration = Duration::from_millis(1000);
/// New connections need a moment before they can be judged.
const SETTLE: Duration = Duration::from_millis(700);
/// If they are not all there by then, they are judged all the same.
const PATIENCE: Duration = Duration::from_secs(4);
/// With less time left than this, trying costs more than it brings.
const WORTH: f64 = 3.;
/// After a decision, the line may have changed.
const AGAIN: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    /// The first connection becomes faster by itself for a while.
    Starting,
    /// More than before are open. This was the speed without them, and this many there were.
    Trying {
        before: f64,
        count: usize,
        since: Duration,
        /// Since when all of them are there.
        ready: Option<Duration>,
    },
    Settled(Duration),
}

/// What the tests of this download have shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Learned {
    /// The speed with one connection, and the best one with this many.
    pub alone: f64,
    pub best: f64,
    pub count: usize,
    /// More connections were tried and did not help.
    pub no_more: bool,
    /// The site asked for fewer.
    pub asked: bool,
}

#[derive(Debug)]
pub struct Tuner {
    want: usize,
    most: usize,
    phase: Phase,
    /// When how much was there.
    seen: Vec<(Duration, u64)>,
    learned: Learned,
}

impl Tuner {
    /// `known` is what worked for this site before.
    pub fn new(known: Option<usize>, most: usize) -> Self {
        let most = most.clamp(1, MOST);
        Self {
            want: known.unwrap_or(1).clamp(1, most),
            most,
            phase: Phase::Starting,
            seen: Vec::new(),
            learned: Learned::default(),
        }
    }

    pub fn want(&self) -> usize {
        self.want
    }

    pub fn learned(&self) -> Learned {
        self.learned
    }

    /// Bytes per second over the last `WINDOW`, if it has been watched for that long.
    pub fn speed(&self) -> Option<f64> {
        self.speed_before(Duration::ZERO)
    }

    /// The same, but as it was this long ago.
    fn speed_before(&self, ago: Duration) -> Option<f64> {
        let end = self.seen.last()?.0.checked_sub(ago)?;
        let begin = end.checked_sub(WINDOW)?;
        let at = |time: Duration| self.seen.iter().rev().find(|seen| seen.0 <= time);
        let (from, to) = (at(begin)?, at(end)?);
        let time = (to.0 - from.0).as_secs_f64();
        (time > 0.).then(|| (to.1 - from.1) as f64 / time)
    }

    /// `now` is the time since the first byte, `open` the connections that deliver something.
    /// Returns how many there should be.
    pub fn tick(&mut self, now: Duration, received: u64, left: u64, open: usize) -> usize {
        self.seen.push((now, received));
        let old = now.saturating_sub(WINDOW * 3);
        self.seen.retain(|seen| seen.0 >= old);
        let Some(speed) = self.speed() else {
            return self.want;
        };
        if speed > self.learned.best {
            self.learned.best = speed;
            self.learned.count = open;
        }
        match self.phase {
            Phase::Starting => {
                let calm = self
                    .speed_before(WINDOW / 2)
                    .is_some_and(|before| speed < before * CLEARLY);
                if calm || now > WINDOW * 3 {
                    if self.want == 1 {
                        self.learned.alone = speed;
                    }
                    self.try_more(now, speed, left);
                }
            }
            Phase::Trying {
                before,
                count,
                since,
                ready,
            } => {
                if ready.is_none() {
                    if open >= self.want || now - since > PATIENCE {
                        self.phase = Phase::Trying {
                            before,
                            count,
                            since,
                            ready: Some(now),
                        };
                    }
                } else if ready.is_some_and(|ready| now - ready >= SETTLE + WINDOW) {
                    if speed >= before * CLEARLY {
                        self.try_more(now, speed, left);
                    } else {
                        self.want = count;
                        self.learned.no_more = true;
                        self.phase = Phase::Settled(now);
                    }
                }
            }
            Phase::Settled(since) => {
                if now - since > AGAIN && !self.learned.asked {
                    self.try_more(now, speed, left);
                }
            }
        }
        self.want
    }

    fn try_more(&mut self, now: Duration, speed: f64, left: u64) {
        let more = (self.want * 2).min(self.most);
        if more == self.want || (left as f64) < speed * WORTH {
            self.phase = Phase::Settled(now);
            return;
        }
        self.phase = Phase::Trying {
            before: speed,
            count: self.want,
            since: now,
            ready: None,
        };
        self.want = more;
    }

    /// The site asked for less, or refused another connection while `open` were there. It is
    /// not asked for more again.
    pub fn slow_down(&mut self, now: Duration, open: usize) {
        self.want = self.want.min(open.max(1));
        self.most = self.want;
        self.learned.asked = true;
        self.phase = Phase::Settled(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs a download of this size through a made-up line, and returns the number of
    /// connections at the end, the most there ever were, and the seconds it took.
    fn run(size: u64, mut tuner: Tuner, line: impl Fn(f64, usize) -> f64) -> (usize, usize, f64) {
        let step = 0.1;
        let (mut received, mut time, mut most) = (0f64, 0., 0);
        while (received as u64) < size {
            time += step;
            let open = tuner.want();
            received += line(time, open) * step;
            let left = size.saturating_sub(received as u64);
            tuner.tick(Duration::from_secs_f64(time), received as u64, left, open);
            most = most.max(open);
        }
        (tuner.want(), most, time)
    }

    const MB: f64 = 1e6;

    #[test]
    fn more_only_if_it_helps() {
        let new = || Tuner::new(None, MOST);
        // The line is full with one connection.
        assert_eq!(run(400_000_000, new(), |_, _| 20. * MB).0, 1);
        // Every connection gets the same: as many as allowed.
        let (at_end, _, time) = run(400_000_000, new(), |_, open| open as f64 * MB);
        assert_eq!(at_end, MOST);
        assert!(time < 60., "{time}");
        // The same until the line is full, after four.
        let full = |_, open: usize| (open as f64 * 5. * MB).min(20. * MB);
        let (at_end, most, _) = run(400_000_000, new(), full);
        assert_eq!((at_end, most), (4, 8));
        // More connections make it slower.
        assert_eq!(
            run(200_000_000, new(), |_, open| 10. * MB / open as f64).0,
            1
        );
    }

    #[test]
    fn a_small_or_quick_file_is_not_a_test() {
        let new = || Tuner::new(None, MOST);
        assert_eq!(run(5_000_000, new(), |_, open| open as f64 * 2. * MB).1, 1);
        assert_eq!(run(300_000_000, new(), |_, _| 200. * MB).1, 1);
    }

    #[test]
    fn a_slow_start_is_not_a_reason() {
        // It gets faster by itself, for two seconds.
        let line = |time: f64, _| (time / 2.).min(1.) * 20. * MB;
        assert_eq!(run(400_000_000, Tuner::new(None, MOST), line).0, 1);
    }

    #[test]
    fn a_site_that_asks_for_less_gets_less() {
        let mut tuner = Tuner::new(Some(8), MOST);
        assert_eq!(tuner.want(), 8);
        tuner.slow_down(Duration::from_secs(1), 3);
        let (at_end, most, _) = run(400_000_000, tuner, |_, open| open as f64 * MB);
        assert_eq!((at_end, most), (3, 3));
    }
}
