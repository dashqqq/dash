//! Reads the older kind of stream pieces, MPEG transport streams, and bare AAC.
//!
//! Windows could read them too, but it cuts large frames into several and forgets their
//! order, so the film would stutter. Everything here comes from a website: nothing is
//! trusted, and nothing is larger than it may be.

use std::{
    collections::VecDeque,
    fs::File,
    io::{BufReader, ErrorKind, Read},
    path::Path,
};

use crate::frames::{CODE, Fault, Frame, Look, SECOND, Source, parts, rate, size};

const PACKET: usize = 188;
/// More than any real frame.
const MOST: usize = 32 << 20;
/// A film whose sound begins later than this is not one.
const AHEAD: usize = 20_000;

const H264: u8 = 0x1b;
const AAC: u8 = 0x0f;

/// The clock runs with 90000 steps for each second, in 33 bits, and may begin anywhere.
#[derive(Default)]
struct Clock {
    last: Option<i64>,
}

impl Clock {
    fn read(&mut self, raw: i64) -> i64 {
        const ROUND: i64 = 1 << 33;
        let mut time = raw;
        if let Some(last) = self.last {
            // The nearest one to the last.
            time += (last - raw + ROUND / 2).div_euclid(ROUND) * ROUND;
        }
        self.last = Some(time);
        time
    }
}

fn ticks(time: i64) -> i64 {
    time * SECOND / 90_000
}

#[derive(Default)]
struct Track {
    id: Option<u16>,
    buffer: Vec<u8>,
    clock: Clock,
    /// Without their length, which only the next one tells.
    frames: VecDeque<Frame>,
    look: Option<Look>,
    /// Sound that does not say when it is played goes on where the last ended.
    next: Option<i64>,
    /// The beginning of a frame of sound that goes on in the next packet.
    rest: Vec<u8>,
    /// Whether every picture begins with a marker, once that is known.
    marked: Option<bool>,
    /// When the unfinished picture is shown and decoded.
    open: Option<(i64, i64)>,
}

struct Packets {
    file: BufReader<File>,
    table: Option<u16>,
    picture: Track,
    sound: Track,
    known: bool,
    ended: bool,
}

impl Packets {
    fn open(path: &Path) -> Result<Self, Fault> {
        Ok(Self {
            file: BufReader::with_capacity(1 << 16, File::open(path)?),
            table: None,
            picture: Track::default(),
            sound: Track::default(),
            known: false,
            ended: false,
        })
    }

    /// Reads one packet. False at the end.
    fn step(&mut self) -> Result<bool, Fault> {
        if self.ended {
            return Ok(false);
        }
        let mut packet = [0; PACKET];
        match self.file.read_exact(&mut packet) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => {
                self.ended = true;
                self.picture.end()?;
                self.sound.sound()?;
                return Ok(false);
            }
            Err(error) => return Err(error.into()),
        }
        if packet[0] != 0x47 {
            return Err(Fault::Broken);
        }
        let begins = packet[1] & 0x40 != 0;
        let id = u16::from(packet[1] & 0x1f) << 8 | u16::from(packet[2]);
        let kind = packet[3] >> 4 & 3;
        if packet[1] & 0x80 != 0 || kind & 1 == 0 {
            return Ok(true);
        }
        let skip = if kind & 2 != 0 {
            usize::from(packet[4]) + 1
        } else {
            0
        };
        let Some(body) = packet.get(4 + skip..) else {
            return Err(Fault::Broken);
        };
        let film = Some(id) == self.picture.id || Some(id) == self.sound.id;
        if film && packet[3] >> 6 != 0 {
            return Err(Fault::Protected);
        }
        if id == 0 && begins {
            let table = section(body)?;
            // The first program that is not only about the network.
            let programs = table.as_chunks::<4>().0.iter();
            let first = programs
                .map(|it| (it[..2] != [0, 0], &it[2..]))
                .find(|it| it.0);
            let (_, place) = first.ok_or(Fault::Unknown)?;
            self.table = Some(u16::from(place[0] & 0x1f) << 8 | u16::from(place[1]));
        } else if Some(id) == self.table && begins {
            self.streams(section(body)?)?;
        } else if Some(id) == self.picture.id {
            if begins {
                self.picture.picture()?;
            }
            self.picture.add(body, begins)?;
        } else if Some(id) == self.sound.id {
            if begins {
                self.sound.sound()?;
            }
            self.sound.add(body, begins)?;
        }
        Ok(true)
    }

    fn streams(&mut self, table: &[u8]) -> Result<(), Fault> {
        let long = |at: usize| {
            Some(usize::from(*table.get(at)? & 0xf) << 8 | usize::from(*table.get(at + 1)?))
        };
        let (mut picture, mut sound) = (None, None);
        let mut at = 4 + long(2).ok_or(Fault::Broken)?;
        while let Some(entry) = table.get(at..at + 5) {
            let id = u16::from(entry[1] & 0x1f) << 8 | u16::from(entry[2]);
            match entry[0] {
                H264 => picture = picture.or(Some(id)),
                AAC => sound = sound.or(Some(id)),
                // The kinds that Apple uses for protected films.
                0xdb | 0xcf | 0xc1 | 0xc2 => return Err(Fault::Protected),
                // Another sound or picture that would be missing in the file.
                0x01..=0x04 | 0x10 | 0x11 | 0x24 | 0x81 | 0x87 => return Err(Fault::Unknown),
                _ => {}
            }
            at += 5 + long(at + 3).ok_or(Fault::Broken)?;
        }
        // A piece can have other numbers than the one before, also each other's.
        if self.known && (picture, sound) != (self.picture.id, self.sound.id) {
            self.picture.end()?;
            self.sound.sound()?;
        }
        (self.picture.id, self.sound.id) = (picture, sound);
        self.known = true;
        Ok(())
    }
}

/// What a table says, if it fits into one packet, as all do in practice.
fn section(body: &[u8]) -> Result<&[u8], Fault> {
    let start = 1 + usize::from(*body.first().ok_or(Fault::Broken)?);
    let head = body.get(start..start + 8).ok_or(Fault::Broken)?;
    let long = usize::from(head[1] & 0xf) << 8 | usize::from(head[2]);
    // Without the head and the sum at the end.
    let end = (start + 3 + long).checked_sub(4).ok_or(Fault::Broken)?;
    body.get(start + 8..end).ok_or(Fault::Unknown)
}

fn stamp(bytes: &[u8]) -> Option<i64> {
    let part = |at: usize| bytes.get(at).map(|&it| i64::from(it));
    Some(
        (part(0)? >> 1 & 7) << 30
            | part(1)? << 22
            | (part(2)? >> 1) << 15
            | part(3)? << 7
            | part(4)? >> 1,
    )
}

/// When a frame is shown and decoded, and its bytes.
type Unpacked = (Option<i64>, Option<i64>, Vec<u8>);

impl Track {
    fn add(&mut self, body: &[u8], begins: bool) -> Result<(), Fault> {
        // Whatever comes before the first beginning cannot be used.
        if begins || !self.buffer.is_empty() {
            self.buffer.extend(body);
        }
        match self.buffer.len() > MOST {
            true => Err(Fault::Broken),
            false => Ok(()),
        }
    }

    /// When the packed frame is shown and decoded, and its bytes.
    fn unpack(&mut self) -> Result<Option<Unpacked>, Fault> {
        let whole = std::mem::take(&mut self.buffer);
        if whole.is_empty() {
            return Ok(None);
        }
        let head = whole.get(..9).ok_or(Fault::Broken)?;
        if head[..3] != [0, 0, 1] {
            return Err(Fault::Broken);
        }
        if head[6] & 0x30 != 0 {
            return Err(Fault::Protected);
        }
        let begin = 9 + usize::from(head[8]);
        let mut end = whole.len();
        let long = usize::from(head[4]) << 8 | usize::from(head[5]);
        if long > 0 {
            // Otherwise it goes on to its end.
            end = end.min(6 + long);
        }
        let body = whole.get(begin..end).ok_or(Fault::Broken)?.to_vec();
        let time = (head[7] & 0x80 != 0).then(|| stamp(&whole[9..])).flatten();
        let decode = (head[7] & 0x40 != 0)
            .then(|| stamp(whole.get(14..)?))
            .flatten();
        let decode = decode.or(time).map(|it| self.clock.read(it));
        // Near the other one, whatever the clock does.
        let time = time.zip(decode).map(|(time, decode)| {
            let mut near = Clock { last: Some(decode) };
            near.read(time)
        });
        Ok(Some((time, decode, body)))
    }

    fn picture(&mut self) -> Result<(), Fault> {
        let Some((time, decode, bytes)) = self.unpack()? else {
            return Ok(());
        };
        let stamp = time.zip(decode);
        let marked = *self
            .marked
            .get_or_insert_with(|| marker(&bytes, 0).is_some());
        if !marked {
            // Then each packet has one picture, or nobody could tell.
            return self.shown(stamp, bytes);
        }
        // The marker itself can be cut in two.
        let mut from = self.rest.len().saturating_sub(3);
        self.rest.extend(bytes);
        let mut stamp = stamp;
        while let Some(at) = marker(&self.rest, from) {
            let rest = self.rest.split_off(at);
            let whole = std::mem::replace(&mut self.rest, rest);
            if let Some(open) = self.open.take() {
                self.shown(Some(open), whole)?;
            }
            self.open = Some(stamp.take().ok_or(Fault::Unknown)?);
            from = 4;
        }
        match self.rest.len() > MOST {
            true => Err(Fault::Broken),
            false => Ok(()),
        }
    }

    /// Nothing more comes, at least not under this number.
    fn end(&mut self) -> Result<(), Fault> {
        self.picture()?;
        let rest = std::mem::take(&mut self.rest);
        match self.open.take() {
            Some(open) => self.shown(Some(open), rest),
            None => Ok(()),
        }
    }

    /// One whole picture.
    fn shown(&mut self, stamp: Option<(i64, i64)>, bytes: Vec<u8>) -> Result<(), Fault> {
        let (time, decode) = stamp.ok_or(Fault::Unknown)?;
        let kinds: Vec<u8> = parts(&bytes).map(|part| part[0] & 0x1f).collect();
        if self.look.is_none() {
            let sets = parts(&bytes).filter(|part| matches!(part[0] & 0x1f, 7 | 8));
            let header: Vec<u8> = sets.flat_map(|set| [&CODE, set].concat()).collect();
            let set = parts(&bytes).find(|part| part[0] & 0x1f == 7);
            let Some(set) = set else {
                // Nothing before the first whole picture can be shown.
                return Ok(());
            };
            let (width, height) = size(set).ok_or(Fault::Unknown)?;
            self.look = Some(Look::Picture {
                width,
                height,
                header,
            });
        }
        self.frames.push_back(Frame {
            time: ticks(time),
            decode: ticks(decode),
            long: 0,
            is_key: kinds.contains(&5),
            bytes,
        });
        Ok(())
    }

    fn sound(&mut self) -> Result<(), Fault> {
        if let Some((time, _, bytes)) = self.unpack()? {
            self.packed(time.map(ticks), &bytes)?;
        }
        Ok(())
    }

    /// Takes frames of AAC with their small heads apart.
    fn packed(&mut self, time: Option<i64>, bytes: &[u8]) -> Result<(), Fault> {
        let rest = std::mem::take(&mut self.rest);
        if !rest.is_empty() {
            let whole = [&rest, bytes].concat();
            if let Some(long) = adts(&whole)?.filter(|&it| it >= rest.len()) {
                // What follows must begin like a frame. Otherwise the first half belongs to
                // something that never came.
                let after = whole.get(long..).unwrap_or_default();
                if after.is_empty()
                    || after[0] == 0xff && after.get(1).is_none_or(|it| it & 0xf6 == 0xf0)
                {
                    if long > whole.len() {
                        self.rest = whole;
                        return Ok(());
                    }
                    self.frames_of(None, &whole[..long])?;
                    return self.frames_of(time, &whole[long..]);
                }
            }
        }
        self.frames_of(time, bytes)
    }

    fn frames_of(&mut self, time: Option<i64>, mut bytes: &[u8]) -> Result<(), Fault> {
        if bytes.is_empty() {
            return Ok(());
        }
        let mut time = time.or(self.next).ok_or(Fault::Unknown)?;
        while !bytes.is_empty() {
            let Some(long) = adts(bytes)?.filter(|&it| it <= bytes.len()) else {
                self.rest = bytes.to_vec();
                break;
            };
            let head = &bytes[..7];
            let skip = if head[1] & 1 == 1 { 7 } else { 9 };
            let body = bytes.get(skip..long).ok_or(Fault::Broken)?;
            let (kind, index) = ((head[2] >> 6) + 1, head[2] >> 2 & 0xf);
            let channels = (head[2] & 1) << 2 | head[3] >> 6;
            let rate = rate(index).ok_or(Fault::Broken)?;
            let look = Look::Sound {
                rate,
                channels: u32::from(channels),
                config: vec![kind << 3 | index >> 1, index << 7 | channels << 3],
            };
            if *self.look.get_or_insert_with(|| look.clone()) != look {
                return Err(Fault::Mixed);
            }
            let each = 1024 * SECOND / i64::from(rate);
            self.frames.push_back(Frame {
                time,
                decode: time,
                long: each,
                is_key: true,
                bytes: body.to_vec(),
            });
            time += each;
            bytes = &bytes[long..];
        }
        self.next = Some(time);
        Ok(())
    }

    /// The first one, once its length is known.
    fn take(&mut self, ended: bool) -> Option<Frame> {
        if self.frames.len() < 2 && !ended {
            return None;
        }
        let mut frame = self.frames.pop_front()?;
        if frame.long == 0 {
            let after = self.frames.front().map(|next| next.decode - frame.decode);
            frame.long = after
                .filter(|&it| it > 0 && it < SECOND)
                .unwrap_or(SECOND / 30);
        }
        Some(frame)
    }
}

/// Picture and sound of one file, read together.
pub struct Stream {
    packets: Packets,
    wants_picture: bool,
    look: Look,
}

impl Stream {
    /// `None` if the file has no such part.
    pub fn open(path: &Path, picture: bool) -> Result<Option<Self>, Fault> {
        let mut packets = Packets::open(path)?;
        let mut steps = 0;
        loop {
            let track = if picture {
                &mut packets.picture
            } else {
                &mut packets.sound
            };
            if let Some(look) = track.look.clone() {
                return Ok(Some(Self {
                    packets,
                    wants_picture: picture,
                    look,
                }));
            }
            let missing = packets.known
                && match picture {
                    true => packets.picture.id.is_none(),
                    false => packets.sound.id.is_none(),
                };
            if missing || !packets.step()? || steps > AHEAD {
                return Ok(None);
            }
            packets.forget(picture);
            steps += 1;
        }
    }
}

impl Packets {
    /// The other part is read by someone else.
    fn forget(&mut self, picture: bool) {
        match picture {
            true => self.sound.frames.clear(),
            false => self.picture.frames.clear(),
        }
    }
}

impl Source for Stream {
    fn look(&self) -> &Look {
        &self.look
    }

    fn next(&mut self) -> Result<Option<Frame>, Fault> {
        loop {
            let ended = self.packets.ended;
            let track = match self.wants_picture {
                true => &mut self.packets.picture,
                false => &mut self.packets.sound,
            };
            if let Some(frame) = track.take(ended) {
                return Ok(Some(frame));
            }
            if ended {
                return Ok(None);
            }
            self.packets.step()?;
            self.packets.forget(self.wants_picture);
        }
    }
}

/// Bare AAC. Each piece begins with a note that says when it is played.
pub struct Bare {
    file: BufReader<File>,
    track: Track,
    look: Look,
    ended: bool,
}

impl Bare {
    pub fn open(path: &Path) -> Result<Self, Fault> {
        let mut bare = Self {
            file: BufReader::with_capacity(1 << 16, File::open(path)?),
            track: Track::default(),
            look: Look::Sound {
                rate: 0,
                channels: 0,
                config: Vec::new(),
            },
            ended: false,
        };
        bare.step()?;
        bare.look = bare.track.look.clone().ok_or(Fault::Unknown)?;
        Ok(bare)
    }

    fn step(&mut self) -> Result<(), Fault> {
        let mut head = [0; 10];
        if let Err(error) = self.file.read_exact(&mut head[..7]) {
            self.ended = true;
            return match error.kind() {
                ErrorKind::UnexpectedEof => Ok(()),
                _ => Err(error.into()),
            };
        }
        if head[..3] == *b"ID3" {
            self.file.read_exact(&mut head[7..])?;
            let long = head[6..]
                .iter()
                .fold(0, |long, &it| long << 7 | usize::from(it & 0x7f));
            if long > 1 << 20 {
                return Err(Fault::Broken);
            }
            let mut note = vec![0; long];
            self.file.read_exact(&mut note)?;
            const NAME: &[u8] = b"com.apple.streaming.transportStreamTimestamp\0";
            let at = note.windows(NAME.len()).position(|it| it == NAME);
            let raw = at.and_then(|at| note.get(at + NAME.len()..)?.first_chunk::<8>().copied());
            if let Some(raw) = raw {
                let raw = i64::from_be_bytes(raw) & ((1 << 33) - 1);
                self.track.next = Some(ticks(self.track.clock.read(raw)));
            }
            return Ok(());
        }
        let long =
            usize::from(head[3] & 3) << 11 | usize::from(head[4]) << 3 | usize::from(head[5] >> 5);
        let rest = long.checked_sub(7).ok_or(Fault::Broken)?;
        let mut whole = head[..7].to_vec();
        whole.resize(7 + rest, 0);
        self.file.read_exact(&mut whole[7..])?;
        self.track.next.get_or_insert(0);
        self.track.packed(None, &whole)
    }
}

impl Source for Bare {
    fn look(&self) -> &Look {
        &self.look
    }

    fn next(&mut self) -> Result<Option<Frame>, Fault> {
        while self.track.frames.is_empty() && !self.ended {
            self.step()?;
        }
        Ok(self.track.frames.pop_front())
    }
}

/// Where the next marker is that begins a picture.
fn marker(bytes: &[u8], from: usize) -> Option<usize> {
    let rest = bytes.get(from..)?;
    let at = rest
        .windows(4)
        .position(|it| it[..3] == [0, 0, 1] && it[3] & 0x1f == 9)?;
    let at = from + at;
    // Its code may have one more zero.
    Some(at - usize::from(at > 0 && bytes[at - 1] == 0))
}

/// How long the frame of AAC that begins here is with its head. `None` if too little is here
/// to tell.
fn adts(bytes: &[u8]) -> Result<Option<usize>, Fault> {
    if bytes[0] != 0xff || bytes.get(1).is_some_and(|it| it & 0xf6 != 0xf0) {
        return Err(Fault::Unknown);
    }
    let Some(head) = bytes.get(..7) else {
        return Ok(None);
    };
    let long =
        usize::from(head[3] & 3) << 11 | usize::from(head[4]) << 3 | usize::from(head[5] >> 5);
    match long < 7 {
        true => Err(Fault::Broken),
        false => Ok(Some(long)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_goes_around() {
        let mut clock = Clock::default();
        let end = 1 << 33;
        assert_eq!(clock.read(end - 10), end - 10);
        assert_eq!(clock.read(5), end + 5);
        assert_eq!(clock.read(end - 1), end - 1);
        assert_eq!(clock.read(7), end + 7);
    }

    #[test]
    fn a_time_is_put_together() {
        // From the standard's own layout, for 0x1_2345_6789.
        let time: i64 = 0x1_2345_6789;
        let bytes = [
            0x20 | (time >> 29) as u8 & 0xe | 1,
            (time >> 22) as u8,
            (time >> 14) as u8 | 1,
            (time >> 7) as u8,
            (time << 1) as u8 | 1,
        ];
        assert_eq!(stamp(&bytes), Some(time));
        assert_eq!(stamp(&bytes[..4]), None);
    }

    /// A picture may begin in the middle of a packet. The time belongs to that one.
    #[test]
    fn a_picture_can_begin_anywhere() {
        let set = [
            0x67, 77, 64, 13, 169, 24, 52, 63, 242, 96, 13, 65, 128, 65, 173, 183, 160, 208,
        ];
        let set = [
            &CODE[..],
            &set,
            &[38, 94, 247, 192, 64],
            &CODE,
            &[0x68, 222, 9, 136],
        ]
        .concat();
        let one = |kind: u8, fill: u8, long: usize| {
            let mut bytes = [&CODE[..], &[9, 0xf0]].concat();
            if kind == 0x65 {
                bytes.extend(&set);
            }
            bytes.extend([&CODE[..], &[kind]].concat());
            bytes.extend(vec![fill; long]);
            bytes
        };
        let pictures = [one(0x65, 7, 300), one(0x41, 8, 40), one(0x41, 9, 60)];
        let all = pictures.concat();
        let second = pictures[0].len();
        let third = second + pictures[1].len();
        // At the edge, inside of the first, and inside of the marker of the second.
        for cut in [second, second - 100, second + 2] {
            let mut track = Track::default();
            let put = |track: &mut Track, time: i64, body: &[u8]| {
                track.buffer = vec![0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5];
                let time = time + 90_000;
                track.buffer.extend([
                    0x21 | (time >> 29) as u8 & 0xe,
                    (time >> 22) as u8,
                    (time >> 14) as u8 | 1,
                    (time >> 7) as u8,
                    (time << 1) as u8 | 1,
                ]);
                track.buffer.extend(body);
                track.picture().unwrap();
            };
            put(&mut track, 0, &all[..cut]);
            put(&mut track, 3000, &all[cut..third + 1]);
            put(&mut track, 6000, &all[third + 1..]);
            track.end().unwrap();
            let found: Vec<_> = track
                .frames
                .iter()
                .map(|it| (it.time, it.bytes.clone()))
                .collect();
            let right = pictures.iter().zip(0..);
            let right = right.map(|(it, at)| (ticks(90_000 + 3000 * at), it.clone()));
            assert_eq!(found, right.collect::<Vec<_>>(), "cut at {cut}");
        }
    }

    /// Apple's own tools cut the sound anywhere.
    #[test]
    fn a_frame_of_sound_can_go_on_in_the_next_packet() {
        let frame = |fill: u8, long: usize| {
            let all = long + 7;
            let mut bytes = vec![0xff, 0xf1, 0x4c, 0x80 | (all >> 11) as u8, (all >> 3) as u8];
            bytes.extend([(all << 5) as u8 | 0x1f, 0xfc]);
            bytes.resize(all, fill);
            bytes
        };
        let all = [frame(1, 100), frame(2, 50), frame(3, 70), frame(4, 20)].concat();
        let each = 1024 * SECOND / 48_000;
        // Also in the middle of a head.
        for cut in [3, 60, 107, 110, 114, 150, 164, 200] {
            let mut track = Track::default();
            track.packed(Some(1000), &all[..cut]).unwrap();
            // The time belongs to the first frame that begins here.
            let begins = [0, 107, 164, 241].iter().filter(|&&it| it < cut).count();
            let time = 1000 + each * begins as i64;
            track.packed(Some(time), &all[cut..]).unwrap();
            let found: Vec<_> = track
                .frames
                .iter()
                .map(|it| (it.time, it.bytes[0], it.bytes.len()))
                .collect();
            let right = [(1, 100), (2, 50), (3, 70), (4, 20)];
            let right = right
                .iter()
                .zip(0..)
                .map(|(it, at)| (1000 + each * at, it.0, it.1));
            assert_eq!(found, right.collect::<Vec<_>>(), "cut at {cut}");
        }
        // The rest never comes, as at the edge of an advertisement.
        let mut track = Track::default();
        track.packed(Some(0), &all[..130]).unwrap();
        track.packed(Some(5000), &all).unwrap();
        let found: Vec<_> = track.frames.iter().map(|it| it.bytes[0]).collect();
        assert_eq!(found, [1, 1, 2, 3, 4]);
    }
}
