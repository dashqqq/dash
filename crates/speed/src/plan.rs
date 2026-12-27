//! Which bytes of a file are there, which are on their way, and which are missing.

/// Smaller pieces are not worth a connection of their own.
const LEAST: u64 = 512 << 10;

/// Pieces that do not touch, in order. Each is from the first byte to the one after its last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pieces(Vec<(u64, u64)>);

impl Pieces {
    /// `None` if they are out of order, empty, or overlap.
    pub fn of(list: Vec<(u64, u64)>) -> Option<Self> {
        let each = list.iter().all(|(from, to)| from < to);
        let order = list.windows(2).all(|two| two[0].1 < two[1].0);
        (each && order).then_some(Self(list))
    }

    pub fn list(&self) -> &[(u64, u64)] {
        &self.0
    }

    pub fn sum(&self) -> u64 {
        self.0.iter().map(|(from, to)| to - from).sum()
    }

    pub fn add(&mut self, from: u64, to: u64) {
        if from >= to {
            return;
        }
        // Everything that touches the new one becomes part of it.
        let first = self.0.partition_point(|it| it.1 < from);
        let after = self.0.partition_point(|it| it.0 <= to);
        let (mut start, mut end) = (from, to);
        if first < after {
            start = start.min(self.0[first].0);
            end = end.max(self.0[after - 1].1);
        }
        self.0.splice(first..after, [(start, end)]);
    }

    /// The first piece that is missing between here and there.
    fn first_gap(&self, size: u64) -> Option<(u64, u64)> {
        let mut at = 0;
        for &(from, to) in &self.0 {
            if at < from {
                return Some((at, from));
            }
            at = to;
        }
        (at < size).then_some((at, size))
    }
}

/// One connection and its piece.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: u64,
    pub from: u64,
    pub at: u64,
    pub end: u64,
    /// Bytes per second, as far as is known.
    pub speed: f64,
}

impl Part {
    fn left(&self) -> u64 {
        self.end - self.at
    }
}

#[derive(Debug)]
pub struct Plan {
    size: u64,
    done: Pieces,
    parts: Vec<Part>,
    next: u64,
}

impl Plan {
    pub fn new(size: u64, done: Pieces) -> Self {
        Self {
            size,
            done,
            parts: Vec::new(),
            next: 0,
        }
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn done(&self) -> &Pieces {
        &self.done
    }

    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    pub fn is_whole(&self) -> bool {
        self.done.sum() == self.size
    }

    /// Gives a new connection something to do: what nobody fetches, or else half of what the
    /// slowest one still has. `None` if there is nothing worth it.
    pub fn give(&mut self) -> Option<Part> {
        let mut taken = self.done.clone();
        for part in &self.parts {
            taken.add(part.at, part.end);
        }
        let (from, end) = match taken.first_gap(self.size) {
            Some(gap) => gap,
            None => {
                // The one that would take longest from here. An unknown speed counts as slow.
                let time = |part: &Part| part.left() as f64 / part.speed.max(1.);
                let slow = self
                    .parts
                    .iter_mut()
                    .filter(|part| part.left() >= LEAST * 2)
                    .max_by(|a, b| time(a).total_cmp(&time(b)))?;
                let middle = slow.at + slow.left() / 2;
                let end = std::mem::replace(&mut slow.end, middle);
                (middle, end)
            }
        };
        self.next += 1;
        let part = Part {
            id: self.next,
            from,
            at: from,
            end,
            speed: 0.,
        };
        self.parts.push(part.clone());
        Some(part)
    }

    /// How much this connection may still write, and where.
    pub fn room(&self, id: u64) -> Option<(u64, u64)> {
        let part = self.parts.iter().find(|part| part.id == id)?;
        Some((part.at, part.left()))
    }

    /// These bytes were written. More than the part has is not counted: another one fetches
    /// it. Returns whether the part has more to do.
    pub fn wrote(&mut self, id: u64, at: u64, count: u64) -> bool {
        let Some(part) = self.parts.iter_mut().find(|part| part.id == id) else {
            return false;
        };
        debug_assert_eq!(part.at, at);
        let to = (at + count).min(part.end);
        part.at = to;
        let more = part.at < part.end;
        self.done.add(at, to);
        more
    }

    pub fn set_speed(&mut self, id: u64, speed: f64) {
        if let Some(part) = self.parts.iter_mut().find(|part| part.id == id) {
            part.speed = speed;
        }
    }

    /// The connection has ended. What it did not fetch is free for others.
    pub fn drop_part(&mut self, id: u64) {
        self.parts.retain(|part| part.id != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn pieces_grow_together() {
        let mut pieces = Pieces::default();
        for (from, to) in [
            (10, 20),
            (30, 40),
            (0, 5),
            (5, 10),
            (19, 31),
            (7, 7),
            (50, 60),
        ] {
            pieces.add(from, to);
        }
        assert_eq!(pieces.list(), [(0, 40), (50, 60)]);
        assert_eq!(pieces.sum(), 50);
        pieces.add(0, 100);
        assert_eq!(pieces.list(), [(0, 100)]);
        for bad in [
            vec![(5, 5)],
            vec![(5, 4)],
            vec![(0, 5), (5, 6)],
            vec![(4, 9), (1, 2)],
        ] {
            assert_eq!(Pieces::of(bad), None);
        }
    }

    #[test]
    fn a_new_connection_takes_half_of_the_slowest() {
        let mut plan = Plan::new(100 * MB, Pieces::default());
        let first = plan.give().unwrap();
        assert_eq!((first.from, first.end), (0, 100 * MB));
        assert!(plan.wrote(first.id, 0, 20 * MB));
        let second = plan.give().unwrap();
        assert_eq!((second.from, second.end), (60 * MB, 100 * MB));
        plan.set_speed(first.id, 1e6);
        plan.set_speed(second.id, 100e6);
        let third = plan.give().unwrap();
        assert_eq!((third.from, third.end), (40 * MB, 60 * MB));
        // The first one now stops at 40, even if it reads further.
        assert!(!plan.wrote(first.id, 20 * MB, 25 * MB));
        assert_eq!(plan.done().sum(), 40 * MB);
        // What a lost connection leaves behind comes first.
        plan.wrote(second.id, 60 * MB, 10 * MB);
        plan.drop_part(second.id);
        let fourth = plan.give().unwrap();
        assert_eq!((fourth.from, fourth.end), (70 * MB, 100 * MB));
        assert!(!plan.wrote(second.id, 70 * MB, MB));
    }

    #[test]
    fn crumbs_are_not_divided() {
        let mut plan = Plan::new(LEAST * 2 - 1, Pieces::default());
        plan.give().unwrap();
        assert_eq!(plan.give(), None);
    }

    /// Any order of events fetches every byte exactly once.
    #[test]
    fn every_byte_is_fetched_once() {
        let mut seed = 7u64;
        let mut random = move |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        for _ in 0..200 {
            let size = 1 + random(40 * MB);
            let mut plan = Plan::new(size, Pieces::default());
            let mut fetched = 0;
            while !plan.is_whole() {
                let count = plan.parts().len() as u64;
                if count == 0 || (count < 16 && random(4) == 0) {
                    plan.give();
                    continue;
                }
                let part = plan.parts()[random(count) as usize].clone();
                if random(20) == 0 {
                    plan.drop_part(part.id);
                    continue;
                }
                let before = plan.done().sum();
                let wants = 1 + random(3 * MB);
                let more = plan.wrote(part.id, part.at, wants);
                assert_eq!(plan.done().sum() - before, wants.min(part.end - part.at));
                fetched += wants.min(part.end - part.at);
                if !more {
                    plan.drop_part(part.id);
                }
            }
            assert_eq!(fetched, size);
            assert_eq!(plan.done().list(), [(0, size)]);
        }
    }
}
